// Spotify falso para la sincronización (src/spotify-sync.js con BITCHORD_SPOTIFY_FAKE, ADR-031):
// la API GraphQL del reproductor web, la sesión y las portadas. Puerto fijo (las URLs de las
// portadas salen en las respuestas). Escribe «PORT <n>» y guarda cada petición en argv[2].
//
// Playlists: pl1 (cambia de canciones en la 3.ª lectura), plv (para «solo en BitChord»), pl429 (la
// primera vez responde 429), pl401 (la primera vez 401), plerr (errores de GraphQL), plnone (sin
// nombre), plbad (sin `content`) y caduca (tras leerla, la sesión caduca).
import http from 'node:http';
import fs from 'node:fs';
import zlib from 'node:zlib';

const PORT = 47874;
const BASE = `http://127.0.0.1:${PORT}`;
const log = process.argv[2];
const write = (e) => { if (log) fs.appendFileSync(log, JSON.stringify(e) + '\n'); };
const send = (res, status, body, headers = {}) => {
  res.writeHead(status, { 'Content-Type': 'application/json', ...headers });
  res.end(typeof body === 'string' ? body : JSON.stringify(body));
};

// Un PNG de 3×2 de un color.
function png(r, g, b) {
  const crc = (buf) => { let c = ~0; for (const x of buf) { c ^= x; for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1)); } return ~c >>> 0; };
  const chunk = (type, data) => { const t = Buffer.from(type); const len = Buffer.alloc(4); len.writeUInt32BE(data.length); const c = Buffer.alloc(4); c.writeUInt32BE(crc(Buffer.concat([t, data]))); return Buffer.concat([len, t, data, c]); };
  const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(3, 0); ihdr.writeUInt32BE(2, 4); ihdr[8] = 8; ihdr[9] = 2;
  const raw = Buffer.concat([0, 1].map(() => Buffer.from([0, r, g, b, r, g, b, r, g, b])));
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', ihdr), chunk('IDAT', zlib.deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
}

let signedIn = true;
const seen = {}; // cuántas veces se ha pedido cada cosa
const count = (k) => (seen[k] = (seen[k] || 0) + 1);

const img = (...widths) => ({ items: [{ sources: widths.map((w, i) => ({ url: `${BASE}/img/${w ?? 'x'}-${i}.png`, ...(w == null ? {} : { width: w }) })) }] });
const artists = (...names) => ({ items: names.map((n) => (n == null ? {} : { profile: { name: n } })) });
const track = (id, name, art, album) => ({ __typename: 'Track', uri: 'spotify:track:' + id, name, artists: artists(...art), ...(album == null ? {} : { albumOfTrack: { name: album } }) });

// Las canciones usan títulos de src/mock.js (searchSongs las encuentra) y alguna que no.
const LISTS = {
  pl1: (n) => n < 3
    ? [track('a1', 'Luz de Neón', ['Lúa Vega']), track('a2', 'Midnight Drive - 2011 Remaster', ['The Night Owls', null], 'Álbum 2'), track('a3', 'Olas', ['Marea Alta'])]
    : [track('a1', 'Luz de Neón', ['Lúa Vega']), track('a4', 'Paper Planes', ['Kite Club']), track('a5', 'zzz nada', ['Nadie'])],
  plv: () => [track('b1', 'Golden Hour', ['Solenne']), track('b2', 'Ciudad Dormida', ['Kite Club']), track('a1', 'Luz de Neón', ['Lúa Vega']), { __typename: 'Episode', uri: 'spotify:episode:e1', name: 'Pódcast' }, track('b3', '', ['Sin nombre'])],
  pl429: () => [track('c1', 'Olas', ['Marea Alta'])],
  pl401: () => [track('d1', 'Paper Planes', ['Kite Club'])],
  caduca: () => [track('e1', 'Olas', ['Marea Alta'])],
};
const DETAILS = {
  pl1: { name: 'Lista Uno', description: 'Con <a href="spotify:playlist:x">enlace</a> &amp; cosas &#39;raras&#39; &#x1F600; &nbsp;fin&bogus; ', images: img(300, 640, null) },
  plv: { name: 'Vista', description: '', images: img(null) },
  pl429: { name: 'Muchas peticiones', images: { items: [] } },
  pl401: { name: 'Token caducado', description: '&LT;b&GT;negrita&lt;/b&gt;' },
  plerr: { name: 'Errores' },
  plbad: { name: 'Sin contenido' },
  caduca: { name: 'Caduca', description: 'x' },
};

function gql(op, v, res) {
  if (op === 'libraryV3') {
    const all = [
      { item: { _uri: 'spotify:playlist:pl1', data: { __typename: 'Playlist', name: 'Lista Uno', ownerV2: { data: { name: 'Yo', username: 'yo' } }, content: { totalCount: 3 }, images: img(64, 300, 640) } } },
      { item: { _uri: 'spotify:folder:f1', data: { __typename: 'Folder', name: 'Carpeta' } } },
      { item: { _uri: 'spotify:playlist:plv', data: { __typename: 'Playlist', name: 'Vista', ownerV2: { data: { name: 'Otra', uri: 'spotify:user:yo' } }, images: img(null, null) } } },
      { item: { data: { __typename: 'Playlist', name: 'Sin uri' } } },
      { item: { _uri: 'spotify:playlist:pl429', data: { __typename: 'Playlist', name: 'Muchas peticiones', ownerV2: { data: { name: 'Spotify', username: 'spotify' } }, content: { totalCount: 1 } } } },
      { item: { _uri: 'spotify:playlist:sinnombre', data: { __typename: 'Playlist', name: '' } } },
      {},
    ];
    const page = all.slice(v.offset, v.offset + 3);
    return send(res, 200, { data: { me: { libraryV3: { totalCount: all.length, items: page } } } });
  }
  if (op === 'fetchLibraryTracks') {
    const items = [
      { track: { _uri: 'spotify:track:l1', data: { name: 'Olas', artists: artists('Marea Alta'), albumOfTrack: { name: 'Álbum 3' } } } },
      { track: { _uri: 'spotify:track:l2', data: { name: 'Golden Hour', artists: artists('Solenne') } } },
      { track: { data: { name: 'Sin uri' } } },
      { track: { _uri: 'spotify:track:l3', data: { artists: artists('Sin título') } } },
    ];
    return send(res, 200, { data: { me: { library: { tracks: { totalCount: items.length, items: items.slice(v.offset, v.offset + Math.min(v.limit, 3)) } } } } });
  }
  if (op === 'fetchPlaylist') {
    const id = String(v.uri).split(':').pop();
    const n = count(`${id}:${v.limit}`);
    if (id === 'pl429' && n === 1) return send(res, 429, { error: 'despacio' }, { 'retry-after': '1' });
    if (id === 'pl401' && n === 1) return send(res, 401, { error: { status: 401 } });
    if (id === 'plerr') return send(res, 200, { errors: [{ message: 'Algo falló en GraphQL' }] });
    if (id === 'plnone') return send(res, 200, { data: { playlistV2: { __typename: 'NotFound' } } });
    if (id === 'caduca' && v.limit === 100) signedIn = false;
    const d = DETAILS[id] || {};
    if (v.limit === 1) return send(res, 200, { data: { playlistV2: { ...d, revisionId: `${id}-rev${count(id + ':rev')}` } } });
    if (id === 'plbad') return send(res, 200, { data: { playlistV2: { name: d.name } } });
    const tracks = (LISTS[id] || (() => []))(count(id + ':list'));
    const items = tracks.slice(v.offset, v.offset + 2).map((data) => ({ itemV2: { data } }));
    return send(res, 200, { data: { playlistV2: { ...d, content: { totalCount: tracks.length, items } } } });
  }
  return send(res, 400, { errors: [{ message: `operación desconocida ${op}` }] });
}

http.createServer((req, res) => {
  let raw = '';
  req.on('data', (d) => { raw += d; });
  req.on('end', () => {
    const u = new URL(req.url, BASE);
    const h = req.headers;
    let body = null;
    try { body = raw ? JSON.parse(raw) : null; } catch { body = raw; }
    // (Las portadas que muestra la propia interfaz las pide el navegador: no son del backend.)
    if (!/^Mozilla/.test(h['user-agent'] || '')) write({ method: req.method, path: u.pathname, body, auth: h.authorization || null, clientToken: h['client-token'] || null, accept: h.accept || null, type: h['content-type'] || null, platform: h['app-platform'] || null, origin: h.origin || null, referer: h.referer || null });
    if (u.pathname === '/signed-in') return send(res, 200, { signedIn });
    if (u.pathname === '/login') { signedIn = true; return send(res, 200, { ok: true }); }
    if (u.pathname === '/logout') { signedIn = false; return send(res, 200, { ok: true }); }
    if (u.pathname.startsWith('/img/')) {
      if (u.pathname.includes('x-')) return send(res, 404, 'no hay');
      const w = parseInt(u.pathname.slice(5), 10) || 1;
      res.writeHead(200, { 'Content-Type': 'image/png' });
      return res.end(png(w % 256, 80, 160));
    }
    if (u.pathname === '/pathfinder/v2/query' && req.method === 'POST') return gql(body?.operationName, body?.variables || {}, res);
    return send(res, 404, { error: 'ruta' });
  });
}).listen(PORT, '127.0.0.1', () => console.log(`PORT ${PORT}`));
