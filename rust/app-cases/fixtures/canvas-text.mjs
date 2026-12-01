// Resultados de las funciones de texto de src/canvas.js (norm, splitArtists, clean, mainCredited,
// isCompilation) sobre cadenas trampa, para el test `text_like_js` de rust/app/src/canvas.rs.
// Ejecuta la sección «matching» del archivo original tal cual, sin copiarla.
// Uso (desde la raíz del repo): node rust/app-cases/fixtures/canvas-text.mjs
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const src = fs.readFileSync(path.join(here, '..', '..', '..', 'src', 'canvas.js'), 'utf8');
const start = src.indexOf('// ---------------------------------------------------------------- matching');
const end = src.indexOf('// ---------------------------------------------------------------- Apple Music');
const fns = new Function(`${src.slice(start, end)}; return { norm, splitArtists, clean, mainCredited, isCompilation };`)();

const STRINGS = [
  '', ' ', 'Luz de Neón (Official Video)', 'Ana Sol, Beto', 'Ana Sol & Beto', 'A × B', 'A×B', 'A x B', 'Ax B', 'A X B',
  'Max Power', 'Taylor Swift feat. Post Malone', 'Taylor Swift Feat Post', 'X ft. Y', 'Xft.Y', 'loft', 'featuring',
  'A Featuring B', 'Someone With Me', 'withdrawn', 'Ñwith', 'éfeat. x', 'feat.', 'Garden [Lyrics] | Official Video',
  'Song (from "Film")', 'Song (Lyrical Video) [HD]', 'Song | Part 2 | Extra', 'Song|Pipe', 'Full Song 4K VIDEO',
  'Official Music Video', 'OFFICIAL AUDIO yes', 'officialvideo', '4ſ video', 'ofﬁcial video', 'Official' + String.fromCharCode(0xa0) + 'Video',
  'İstanbul', 'KELVIN ' + String.fromCharCode(0x212a) + '', 'ǅemal', 'Straße', 'ΟΔΟΣ', 'Ⅻ', 'Ⓐⓑ', 'ｆｕｌｌ', '١٢٣ digits', 'tab\there',
  'nel\u0085here', 'bom' + String.fromCharCode(0xfeff) + 'here', 'line' + String.fromCharCode(0x2028) + 'sep', '🎵 Emoji 🎶 Song', 'a' + String.fromCharCode(0x301) + 'e' + String.fromCharCode(0x300) + '', 'Beyoncé', 'Sigur Rós',
  'AC/DC', 'Guns N\' Roses', 'Earth, Wind & Fire', 'Simon & Garfunkel', 'Tyler, the Creator', '   multiple   spaces   ',
  '[only brackets]', '(official)', '(Official) [x] | y', 'Ceniza!', 'Fuego, , 7', 'Today\'s Hits', 'DJ Mix vol. 1',
  'Apple Music 1', 'The Sessions', 'Essentials', 'mixed up', 'set list', 'Playlist',
];

const out = {
  strings: STRINGS,
  norm: STRINGS.map(fns.norm),
  split: STRINGS.map(fns.splitArtists),
  clean: STRINGS.map(fns.clean),
  compilation: STRINGS.map(fns.isCompilation),
  credited: STRINGS.flatMap((w) => STRINGS.slice(0, 40).map((g) => (fns.mainCredited(w, g) ? 1 : 0))).join(''),
};
fs.writeFileSync(path.join(here, 'canvas-text.json'), JSON.stringify(out, null, 1) + '\n');
console.log(`${STRINGS.length} cadenas → rust/app-cases/fixtures/canvas-text.json`);
