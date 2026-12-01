// YouTube y lrclib falsos para las descargas (src/downloads.js con BITCHORD_DOWNLOAD_FAKE y
// BITCHORD_LRCLIB_URL, ADR-036): resolveStream, el audio por rangos, las portadas y las letras.
// Puerto fijo (las URLs de las portadas quedan en el índice). Escribe «PORT <n>» y guarda cada
// petición en argv[2]. El audio son las entradas de fixtures/mux-cases.mjs (deterministas).
//
// Canciones (por id): opus1 (WebM en varios rangos, con portada JPEG y letra), m4a1 (MP4, portada
// PNG), refuse (403 a mitad: otro cliente con el mismo tamaño), refuse2 (403 y el otro cliente
// tiene otro tamaño: reintentos), e500 (siempre 500), full200 (ignora Range: 200 entero),
// badresolve (resolveStream falla) y slow (tarda en resolverse).
import http from 'node:http';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const PORT = 47875;
const BASE = `http://127.0.0.1:${PORT}`;
const here = path.dirname(fileURLToPath(import.meta.url));
const log = process.argv[2];
const write = (e) => { if (log) fs.appendFileSync(log, JSON.stringify(e) + '\n'); };

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'bitchord-dl-fake-'));
execFileSync(process.execPath, [path.join(here, '..', 'fixtures', 'mux-cases.mjs'), dir], { stdio: 'ignore' });
const file = (n) => fs.readFileSync(path.join(dir, n));
const AUDIO = { webm: file('webm-paginas-vacio.in'), mp4: file('mp4-normal-completo-sin.in') };
const JPEG = file('mp4-normal-completo-jpeg.cover');
const PNG = file('mp4-normal-completo-png.cover');

const stream = (id, kind, client, extra = {}) => ({
  url: `${BASE}/a/${kind}?id=${id}&c=${client}`, headers: { 'X-Cliente': client, 'User-Agent': 'falso/1.0' },
  size: AUDIO[kind].length, chunk: kind === 'webm' ? 6000 : 700,
  mime: kind === 'webm' ? 'audio/webm; codecs="opus"' : 'audio/mp4; codecs="mp4a.40.2"',
  codec: kind === 'webm' ? 'opus' : 'mp4a.40.2', bitrate: kind === 'webm' ? 160 : 128, itag: kind === 'webm' ? 251 : 140, clientName: client, ...extra,
});
const seen = {};
const count = (k) => (seen[k] = (seen[k] || 0) + 1);

function resolve(b, res) {
  const n = count('resolve:' + b.id);
  const ok = (s) => send(res, 200, s);
  switch (b.id) {
    case 'opus1': return ok(stream('opus1', 'webm', 'ANDROID'));
    case 'm4a1': return ok(stream('m4a1', 'mp4', 'IOS'));
    case 'refuse': return ok(stream('refuse', 'webm', n === 1 ? 'MALO' : 'BUENO'));
    case 'refuse2': return ok(n === 1 ? stream('refuse2', 'webm', 'MALO') : { ...stream('refuse2', 'webm', 'OTRO'), size: 5 });
    case 'e500': return ok(stream('e500', 'mp4', 'X'));
    case 'full200': return ok(stream('full200', 'mp4', 'Y'));
    case 'slow': case 'slow2': case 'slow3': return setTimeout(() => ok(stream(b.id, 'mp4', 'LENTO')), 1500);
    case 'badresolve': return send(res, 500, 'Este vídeo no está disponible', 'text/plain');
    default: return ok(stream(b.id, 'mp4', 'Z'));
  }
}

function audio(u, req, res) {
  const kind = u.pathname.split('/').pop();
  const data = AUDIO[kind];
  const id = u.searchParams.get('id'), client = u.searchParams.get('c');
  const m = /bytes=(\d+)-(\d+)/.exec(req.headers.range || '');
  const start = m ? +m[1] : 0, end = m ? Math.min(+m[2], data.length - 1) : data.length - 1;
  if (id === 'e500') return send(res, 500, 'no', 'text/plain');
  if (client === 'MALO' && start > 0) return send(res, 403, 'prohibido', 'text/plain');
  if (id === 'full200' || !m) { res.writeHead(200, { 'Content-Type': 'application/octet-stream' }); return res.end(data); }
  res.writeHead(206, { 'Content-Type': 'application/octet-stream', 'Content-Range': `bytes ${start}-${end}/${data.length}` });
  return res.end(data.subarray(start, end + 1));
}

function send(res, status, body, type = 'application/json') {
  res.writeHead(status, { 'Content-Type': type });
  res.end(typeof body === 'string' || Buffer.isBuffer(body) ? body : JSON.stringify(body));
}

http.createServer((req, res) => {
  let raw = '';
  req.on('data', (d) => { raw += d; });
  req.on('end', () => {
    const u = new URL(req.url, BASE);
    let body = null;
    try { body = raw ? JSON.parse(raw) : null; } catch { body = raw; }
    const h = req.headers;
    // (La interfaz pinta las portadas con el navegador: no son del backend.)
    if (!/^Mozilla/.test(h['user-agent'] || '')) {
      write({ method: req.method, path: u.pathname, query: u.search, body, range: h.range || null, cliente: h['x-cliente'] || null, ua: h['user-agent'] === 'falso/1.0' ? 'falso/1.0' : null });
    }
    if (u.pathname === '/resolve') return resolve(body || {}, res);
    if (u.pathname === '/refused') return send(res, 200, { ok: true });
    if (u.pathname.startsWith('/a/')) return audio(u, req, res);
    if (u.pathname.startsWith('/thumb/')) {
      const png = u.pathname.includes('png');
      if (!u.pathname.endsWith('=w1200-h1200-l95-rj')) return send(res, 404, 'tamaño', 'text/plain');
      res.writeHead(200, { 'Content-Type': png ? 'image/png' : 'image/jpeg' });
      return res.end(png ? PNG : JPEG);
    }
    if (u.pathname === '/api/get') {
      const name = u.searchParams.get('track_name') || '';
      if (name === 'Con letra') return send(res, 200, { syncedLyrics: '[00:01.00]Primera línea\n[00:02.50]Segunda ñ', plainLyrics: 'x' });
      if (name === 'Solo texto') return send(res, 200, { syncedLyrics: null, plainLyrics: 'sin tiempos' });
      return send(res, 404, { code: 404 });
    }
    if (u.pathname === '/api/search') return send(res, 200, []);
    return send(res, 404, { error: 'ruta' });
  });
}).listen(PORT, '127.0.0.1', () => console.log(`PORT ${PORT}`));
