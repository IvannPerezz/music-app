// Escribe rust/app-cases/calls/scrobble-discord.json (ADR-029): ListenBrainz, Last.fm y Discord
// contra servidores falsos, con el estado del reproductor que manda la interfaz.
// Uso: node rust/app-cases/fixtures/make-scrobble-case.mjs
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const a = { kind: 'track', id: 'vidA', title: 'Canción A ñ 🎵', artists: [{ name: 'Lúa Vega', id: 'UC1' }, { name: 'Otro', id: null }], album: { id: 'MP1', name: 'Álbum & co' }, duration: 200, thumb: 'https://lh3.example.com/x.jpg' };
const b = { kind: 'track', id: 'Lbbb', title: 'Local corta', artists: [], local: true, duration: 20, thumb: '/cover/Lbbb' };
const c = { kind: 'track', id: 'vidC', title: '', artists: [{ name: '' }], album: null, duration: 0, thumb: null };
const calls = [
  ['wait', 1500], // Discord se conecta al arrancar
  ['listenbrainzValidate', 'buen-token'],
  ['listenbrainzValidate', 'malo'],
  ['lastfmFinish'],
  ['lastfmBegin'],
  ['lastfmFinish'],
  ['wait', 300],
];
// Canción A: 200 s; con scrobblePercent 50 hacen falta 100 s oídos (saltos de menos de 10 s).
for (let p = 0; p <= 108; p += 9) calls.push(['playerState', { track: a, playing: true, position: p, duration: 200 }]);
calls.push(['wait', 500]);
calls.push(['playerState', { track: a, playing: false, position: 108, duration: 200 }]);
// Un salto de más de 10 s no cuenta; volver al principio tras 30 s oídos es otra escucha.
calls.push(['playerState', { track: a, playing: true, position: 150, duration: 200 }]);
calls.push(['playerState', { track: a, playing: true, position: 1, duration: 200 }]);
calls.push(['wait', 300]);
// Local de 20 s: nunca se scrobblea (menos de 30 s), y no lleva botón de YouTube Music.
calls.push(['playerState', { track: b, playing: true, position: 1, duration: 20 }]);
calls.push(['playerState', { track: b, playing: true, position: 19, duration: 0 }]);
calls.push(['playerState', { track: c, playing: true, position: 0, duration: null }]);
calls.push(['playerState', null]);
calls.push(['wait', 300]);
calls.push(['settingsSet', { scrobblePercent: 100 }]);
calls.push(['lastfmLogout']);
calls.push(['settingsSet', { discordRpc: false }]);
calls.push(['wait', 1000]);

const spec = {
  mock: true,
  fakes: { BITCHORD_LISTENBRAINZ_URL: 'scrobble.mjs', BITCHORD_LASTFM_URL: 'scrobble.mjs', BITCHORD_DISCORD_PIPE: 'discord.mjs' },
  seed: { 'settings.json': JSON.stringify({ discordRpc: true, updateCheck: false, listenbrainzToken: 'buen-token', lastfmApiKey: 'clave-prueba', lastfmSecret: 'secreto-prueba', lastfmSession: 'sk-vieja', lastfmUser: 'viejo' }) },
  calls,
  after: ['settings.json'],
};
fs.writeFileSync(path.join(here, '..', 'calls', 'scrobble-discord.json'), JSON.stringify(spec, null, 1));
console.log(`${calls.length} pasos en calls/scrobble-discord.json`);
