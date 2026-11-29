// API de releases de GitHub falsa (ADR-029). Escribe «PORT <n>» y guarda cada petición en argv[2].
// Según el número de petición: la 1.ª, una lista variada; la 2.ª, 404 (nada publicado); la 3.ª,
// 500; después, la lista otra vez.
import http from 'node:http';
import fs from 'node:fs';

const log = process.argv[2];
const write = (e) => { if (log) fs.appendFileSync(log, JSON.stringify(e) + '\n'); };
const asset = (name, size, digest) => ({ name, size, browser_download_url: `https://example.com/${encodeURIComponent(name)}`, ...(digest !== undefined ? { digest } : {}) });
const releases = [
  { tag_name: 'v0.6.71', body: '  - Novedad uno.\n- Novedad dos ñ.  ', html_url: 'https://github.com/x/r/0.6.71', assets: [asset('BitChord-Instalar-0.6.71.EXE', 1000, 'sha256:' + 'AB'.repeat(32))] },
  { tag_name: '0.7.0', body: null, html_url: 'https://github.com/x/r/0.7.0', assets: [asset('notas.txt', 5), asset('BitChord-Instalar-0.7.0.exe', 2000, 'md5:123')] },
  { tag_name: 'v0.8.0-beta', prerelease: true, assets: [asset('b.exe', 1)] },
  { tag_name: 'v0.9.0', draft: true, assets: [asset('d.exe', 1)] },
  { tag_name: 'V0.6.70.2', body: 'Arreglo', html_url: 'https://github.com/x/r/0.6.70.2', assets: [] },
  { tag_name: 'v0.6.70.1', body: 'Esta misma', assets: [asset('igual.exe', 3)] },
  { tag_name: 'v0.6.5', body: 'Vieja', assets: [asset('vieja.exe', 3)] },
  { tag_name: '', body: 'Sin etiqueta', assets: [asset('x.exe', 3)] },
  { tag_name: 'v0.6.70.10', body: 'Diez', html_url: 'https://github.com/x/r/0.6.70.10', assets: [asset('diez.exe', 0)] },
];
let n = 0;
http.createServer((req, res) => {
  n++;
  write({ n, method: req.method, url: req.url, accept: req.headers.accept || null, ua: req.headers['user-agent'] || null });
  if (n === 2) { res.writeHead(404); return res.end('{}'); }
  if (n === 3) { res.writeHead(500); return res.end('{}'); }
  res.writeHead(200, { 'Content-Type': 'application/json' });
  res.end(JSON.stringify(releases));
}).listen(0, '127.0.0.1', function () { console.log(`PORT ${this.address().port}`); });
