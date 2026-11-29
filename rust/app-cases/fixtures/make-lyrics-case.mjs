// Escribe rust/app-cases/calls/lyrics-live.json (ADR-029): canciones conocidas × proveedores de
// letras públicos, contra la app real (sin mock). musixmatch y spicy necesitan la sesión de
// Spotify y youtube el grupo YouTube: van en sus grupos.
// Uso: node rust/app-cases/fixtures/make-lyrics-case.mjs
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const t = (id, title, artist, album, duration) => ({ kind: 'track', id, title, artists: [{ name: artist, id: null }], album: album ? { id: null, name: album } : null, duration });
const songs = [
  t('dQw4w9WgXcQ', 'Never Gonna Give You Up', 'Rick Astley', 'Whenever You Need Somebody', 213),
  t('kJQP7kiw5Fk', 'Despacito (Official Video)', 'Luis Fonsi', 'VIDA', 281),
  t('9bZkp7q19f0', 'Gangnam Style', 'PSY', null, 252),
  t('fJ9rUzIMcZQ', 'Bohemian Rhapsody (Remastered 2011)', 'Queen', 'A Night At The Opera', 355),
  t('hTWKbfoikeg', 'Smells Like Teen Spirit', 'Nirvana', 'Nevermind', 301),
  t('JGwWNGJdvx8', 'Shape of You', 'Ed Sheeran', '÷ (Deluxe)', 263),
  t('60ItHLz5WEA', 'Faded', 'Alan Walker - Topic', null, 212),
  t('mockbailando', 'Bailando', 'Enrique Iglesias', 'SEX AND LOVE', 243),
  t('mockmigente', 'Mi Gente', 'J Balvin', null, 189),
  t('mockgasolina', 'Gasolina', 'Daddy Yankee', 'Barrio Fino', 192),
  t('mockdynamite', 'Dynamite', 'BTS', 'BE', 199),
  t('mocklemon', 'Lemon', '米津玄師', 'STRAY SHEEP', 255),
  t('mockhotel', 'Hotel California (2013 Remaster)', 'Eagles', 'Hotel California', 391),
  t('mockclair', 'Clair de lune', 'Claude Debussy', null, 300),
  t('mocknada', 'zzqx canción que no existe 93847', 'Nadie Nunca', null, 100),
];
const providers = ['lrclib', 'kugou', 'simpmusic', 'unison', 'lyricsplus', 'binilyrics', 'netease', 'betterlyrics', 'betterlyrics_qq'];
const calls = [];
for (const s of songs) for (const p of providers) calls.push(['lyrics', s, p]);
// La caché por proveedor y canción: la segunda vez no se pide nada.
calls.push(['lyrics', songs[0], 'lrclib']);
calls.push(['lyrics', songs[0], 'no-existe']);
calls.push(['spicyTest', '']);
calls.push(['spicyTest', '   ']);
const spec = {
  mock: false,
  // Sin Discord ni búsqueda de actualizaciones al arrancar la app real.
  seed: { 'settings.json': JSON.stringify({ discordRpc: false, updateCheck: false }) },
  calls,
};
fs.writeFileSync(path.join(here, '..', 'calls', 'lyrics-live.json'), JSON.stringify(spec, null, 1));
console.log(`${calls.length} llamadas en calls/lyrics-live.json`);

// lrclib limita las peticiones seguidas (429) y, tras un 429, src/lyrics.js pasa a la búsqueda y
// coge otra versión: en vivo no se puede comparar. Su lógica se prueba con un lrclib falso
// (calls/lyrics-lrclib-fake.json, fakes/lrclib.mjs).
