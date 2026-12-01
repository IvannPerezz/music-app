// Apple Music, Tidal y la lista de la comunidad falsos para las portadas animadas (src/canvas.js,
// ADR-029). Puerto fijo (las URLs de los vídeos salen en las respuestas). Escribe «PORT <n>» al
// arrancar y guarda cada petición, en una línea JSON, en el archivo de argv[2]. Los tokens de Apple
// se apuntan por su nombre («webplay», «plain»…), no por su valor, que cambia con la hora.
//
// Cada canción de rust/app-cases/calls/canvas-fake.json cubre un camino; el término de búsqueda
// decide la respuesta.
import http from 'node:http';
import fs from 'node:fs';

const PORT = 47873;
const BASE = `http://127.0.0.1:${PORT}`;
const log = process.argv[2];
const write = (e) => { if (log) fs.appendFileSync(log, JSON.stringify(e) + '\n'); };

const b64 = (o) => Buffer.from(typeof o === 'string' ? o : JSON.stringify(o)).toString('base64url');
const later = Math.floor(Date.now() / 1000) + 7200;
const jwt = (h, b) => `${b64(h)}.${b64(b)}.firma_${b64(String(Math.random())).slice(0, 6)}`;
const TOKENS = {
  expired: jwt({ alg: 'ES256', kid: 'WebPlayKid' }, { iss: 'x', exp: 1000 }),
  // Una «A» de más al final del cuerpo: Buffer.from(…, 'base64url') la ignora.
  plain: jwt({ alg: 'ES256', kid: 'otro' }, { iss: 'x', exp: later, nota: 'ñ✓' }).replace('.firma', 'A.firma'),
  webplay: jwt({ alg: 'ES256', kid: 'WebPlayKid' }, { iss: 'x', exp: later }),
  root: jwt({ alg: 'ES256' }, { iss: 'AMPWebPlay', exp: `${later}` }),
};
const tokenName = (auth) => Object.entries(TOKENS).find(([, t]) => auth === 'Bearer ' + t)?.[0] || (auth ? 'otro' : null);
let rejected = new Set();
let browse = 0;

const send = (res, status, body, type = 'application/json') => {
  res.writeHead(status, { 'Content-Type': type });
  res.end(typeof body === 'string' ? body : JSON.stringify(body));
};

// ------------------------------------------------------------- HLS
const inf = (codecs, w, uri) => `#EXT-X-STREAM-INF:BANDWIDTH=1000,CODECS="${codecs}",RESOLUTION=${w}x${w}\n${uri}`;
const HLS = {
  // 720 avc1 gana (1080 es demasiado grande, hvc1 no vale); la lista es de un archivo (con MAP).
  'm1.m3u8': `#EXTM3U\r\n${inf('avc1.640028,mp4a', 1080, 'v1080.m3u8')}\r\n${inf('hvc1.2', 640, 'h640.m3u8')}\r\n${inf('avc1.4d401f', 720, 'v720.m3u8')}\r\n${inf('avc1.4d401e', 480, 'sub/v480.m3u8')}\r\n`,
  'v720.m3u8': '#EXTM3U\n#EXT-X-MAP:URI="clip720.mp4"\n#EXTINF:5,\n#EXT-X-BYTERANGE:100@0\nclip720.mp4\n#EXTINF:5,\nclip720.mp4\n#EXT-X-ENDLIST\n',
  // Varios archivos: no es el formato de un solo archivo → sin vídeo.
  'm2.m3u8': `#EXTM3U\n${inf('avc1.4d401f', 600, 'multi.m3u8')}\n`,
  'multi.m3u8': '#EXTM3U\n#EXTINF:5,\nseg1.mp4\n#EXTINF:5,\nseg2.mp4\n',
  // Todas por encima de 768: la más pequeña. URI absoluta y la lista sin MAP.
  'm3.m3u8': `#EXTM3U\n#EXT-X-INDEPENDENT-SEGMENTS\n${inf('avc1.640028', 2048, 'v2048.m3u8')}\n\n#comentario\n${inf('avc1.640028', 1024, `${BASE}/hls/deep/v1024.m3u8?x=1`)}\n`,
  'deep/v1024.m3u8': '#EXTM3U\n#EXTINF:5,\n../clips/full 1024.mp4\n../clips/full_1024.mp4?t=1\n',
  // Sin avc1: sin vídeo.
  'm4.m3u8': `#EXTM3U\n${inf('hvc1.2', 512, 'h512.m3u8')}\n`,
  // MAP distinto del archivo: sin vídeo.
  'm5.m3u8': `#EXTM3U\n${inf('avc1', 300, 'v300.m3u8')}\n`,
  'v300.m3u8': '#EXTM3U\n#EXT-X-MAP:URI="init.mp4"\nclip300.mp4\n',
  // Una variante sin URI detrás y otra con RESOLUTION ausente (tamaño 0).
  'm6.m3u8': `#EXTM3U\n#EXT-X-STREAM-INF:CODECS="avc1"\nv0.m3u8\n#EXT-X-STREAM-INF:CODECS="avc1",RESOLUTION=700x700\n`,
  'v0.m3u8': '#EXTM3U\r\nclip0.mp4\r\n',
};

// ------------------------------------------------------------- Apple
const song = (id, a, rel) => ({ id, type: 'songs', attributes: a, ...(rel ? { relationships: rel } : {}) });
const vid = (file, key = 'motionDetailSquare', field = 'video') => ({ [key]: { [field]: `${BASE}/hls/${file}` } });
function appleSearch(term) {
  if (term.includes('Neón')) return { results: { songs: { data: [
    song('1', { name: 'Luz de Neón', artistName: 'Ana Sol', albumName: 'Éxitos Essentials', editorialVideo: vid('m1.m3u8') }),
    song('2', { name: 'Luz de Neón', artistName: 'Otra Persona', albumName: 'Noches', editorialVideo: vid('m1.m3u8') }),
    song('3', { name: 'Luz de Neón (Remix)', artistName: 'Ana Sol & Beto', albumName: 'Noches', editorialVideo: vid('m3.m3u8') }),
    song('4', { name: 'Luz de Neón', artistName: 'Ana Sol', albumName: 'Noches (Deluxe)', editorialVideo: vid('m1.m3u8') }),
  ] } } };
  if (term.includes('Marea')) return { results: { songs: { data: [
    // Sin vídeo en la canción: álbum por relationships (lista de varios archivos → nada), luego
    // por la URL (id no numérico → se salta), luego por la URL (álbum recopilatorio), luego bien.
    song('10', { name: 'Marea', artistName: 'Mar Alta', albumName: 'Olas' }, { albums: { data: [{ id: '501' }] } }),
    song('11', { name: 'Marea', artistName: 'Mar Alta', albumName: 'Olas', url: 'https://music.apple.com/es/album/olas/abc?i=1' }),
    song('12', { name: 'Marea', artistName: 'Mar Alta', albumName: 'Olas', url: 'https://music.apple.com/es/album/olas/503?i=12' }),
    song('13', { name: 'Marea', artistName: 'Mar Alta', albumName: 'Olas', url: 'https://music.apple.com/es/album/olas/502?i=13' }),
    song('14', { name: 'Otra cosa', artistName: 'Mar Alta', albumName: 'Nada' }), // puntuación < 12
    song('15', { artistName: 'Mar Alta' }),
  ] } } };
  if (term.includes('Ceniza')) return 'REJECT';
  if (term.includes('Humo')) return 'REJECT';
  if (term.includes('Roto')) return '<html>no es json</html>';
  if (term.includes('Cuarzo')) return { results: { songs: { data: [
    song('30', { name: 'Cuarzo', artistName: 'Gema', albumName: 'Minas', editorialVideo: vid('m4.m3u8') }),
    song('31', { name: 'Cuarzo', artistName: 'Gema', albumName: 'Minas', editorialVideo: vid('m5.m3u8', 'motionSquareVideo1x1', 'url') }),
    song('32', { name: 'Cuarzo', artistName: 'Gema', albumName: 'Minas', editorialVideo: { motionDetailRaw: { video: `${BASE}/hls/nope.m3u8` } } }),
    song('33', { name: 'Cuarzo', artistName: 'Gema', albumName: 'Minas', editorialVideo: { otra: 1 } }),
    song('34', { name: 'Cuarzo', artistName: 'Gema', albumName: 'Minas', editorialVideo: vid('m6.m3u8', 'motionDetailRaw') }),
  ] } } };
  if (term.includes('Garden')) return { results: { songs: { data: [
    song('40', { name: 'Garden (feat. Rio)', artistName: 'Taylor Lane', albumName: 'Seasons', editorialVideo: vid('m3.m3u8') }),
  ] } } };
  if (term.includes('Vacío')) return { results: {} };
  return { results: { songs: { data: [] } } };
}
function appleAlbum(id) {
  if (id === '501') return { data: [{ attributes: { name: 'Olas', editorialVideo: vid('m2.m3u8') } }] };
  if (id === '502') return { data: [{ attributes: { name: 'Olas', editorialVideo: vid('m3.m3u8', 'motionSquareVideo1x1') } }] };
  if (id === '503') return { data: [{ attributes: { name: 'Olas: Set List', editorialVideo: vid('m1.m3u8') } }] };
  return { data: [] };
}

// ------------------------------------------------------------- Tidal
function tidal(q) {
  if (q.includes('Ceniza')) return [200, { tracks: { items: [
    { title: 'Ceniza (Live)', artists: [{ name: 'Fuego' }], album: { videoCover: 'a-b-c-d-e' } },
    { title: 'Ceniza', artists: [{ name: 'Otro' }, { name: 'Fuego y más' }], album: { videoCover: 'a-b-c-d-e' } },
    { title: 'CENIZA', artists: [{ name: 'Fuego' }], album: { videoCover: 'sin-guiones' } },
    { title: 'Ceniza!', artists: [{ name: 'Fuego' }, {}, { name: 7 }], album: { videoCover: '1a2b-3c4d-5e6f-7a8b-9c0d', title: 'Brasas' } },
  ] } }];
  if (q.includes('Humo')) return [500, { error: 'mal' }];
  if (q.includes('Roto')) return [200, { tracks: { items: [{ title: 'Roto', artists: [{ name: 'Vidrio' }], album: { videoCover: '1-2-3-4-5' } }] } }];
  if (q.includes('Bruma')) return [200, '{"tracks": ']; // JSON roto: Tidal falla, sigue la comunidad
  return [200, { tracks: { items: [] } }];
}

// ------------------------------------------------------------- comunidad
let communityHits = 0;
const COMMUNITY = { items: [
  { song: 'Humo', artist: 'Chimenea', album: 'Otro disco', url: 'https://x.example/no.mp4' },
  { song: 'Humo blanco', artist: 'La Chimenea Azul', album: '', url: 'https://x.example/humo.mp4' },
  { song: '', artist: 'Chimenea', url: 'https://x.example/vacio.mp4' },
  { song: 'Bruma', artist: 'Niebla', album: 'Valle', url: '' },
  { song: 'Bruma', artist: 'Niebla', album: 'Valle', url: 'https://x.example/bruma.mp4' },
] };

http.createServer((req, res) => {
  const u = new URL(req.url, BASE);
  const p = u.pathname;
  write({
    path: decodeURIComponent(p) === p ? p : p, query: u.search, ua: req.headers['user-agent'] || null,
    auth: tokenName(req.headers.authorization || ''), origin: req.headers.origin || null, referer: req.headers.referer || null,
    tidal: req.headers['x-tidal-token'] || null,
  });
  if (p === '/apple/us/browse') {
    browse++;
    // Mismo script dos veces (se quita el repetido) y uno «-legacy».
    return send(res, 200, `<html><script src="/assets/index~a1B2.js"></script><script src="/assets/index~a1B2.js"></script>
      <link href="/assets/index-legacy-ZZ_9.js"><script src="/assets/other~x.js"></script></html>`, 'text/html');
  }
  if (p === '/apple/assets/index~a1B2.js') {
    const live = [TOKENS.expired, TOKENS.plain, TOKENS.webplay].filter((t) => !rejected.has(t));
    return send(res, 200, `var a="${TOKENS.expired}";var b="${TOKENS.plain}";` + (live.includes(TOKENS.webplay) ? `var c="${TOKENS.webplay}",d="${TOKENS.webplay}";` : ''), 'text/javascript');
  }
  if (p === '/apple/assets/index-legacy-ZZ_9.js') return send(res, 200, `x="${TOKENS.root}"`, 'text/javascript');
  const amp = /^\/amp\/v1\/catalog\/([a-z]+)\/(search|albums\/(\w+))$/.exec(p);
  if (amp) {
    const auth = req.headers.authorization || '';
    const name = tokenName(auth);
    if (!name || name === 'expired' || rejected.has(TOKENS[name])) return send(res, 401, { errors: [] });
    if (amp[2] === 'search') {
      const r = appleSearch(u.searchParams.get('term') || '');
      if (r === 'REJECT') { rejected.add(TOKENS[name]); return send(res, 401, { errors: [{ status: '401' }] }); }
      return send(res, 200, r, typeof r === 'string' ? 'text/html' : 'application/json');
    }
    return send(res, 200, appleAlbum(amp[3]));
  }
  if (p.startsWith('/hls/')) {
    const f = HLS[p.slice(5)];
    return f ? send(res, 200, f, 'application/vnd.apple.mpegurl') : send(res, 404, 'no');
  }
  if (p === '/tidal/v1/search') {
    const [st, body] = tidal(u.searchParams.get('query') || '');
    return send(res, st, body);
  }
  if (p === '/community/canvas.json') {
    communityHits++;
    // La primera vez falla (lista vacía: se vuelve a pedir en la siguiente búsqueda).
    if (communityHits === 1) return send(res, 503, 'ocupado', 'text/plain');
    return send(res, 200, COMMUNITY);
  }
  return send(res, 404, { error: 'ruta' });
}).listen(PORT, '127.0.0.1', () => console.log(`PORT ${PORT}`));
