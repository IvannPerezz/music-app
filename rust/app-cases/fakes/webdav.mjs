// WebDAV falso (ADR-029) en un puerto fijo (los ids de las canciones salen de su URL). Escribe
// «PORT <n>» y guarda cada petición en argv[2]. /dav/ pide usuario «ivan» y contraseña
// «contraseña ñ»; /pub/ no pide nada. Las respuestas mezclan prefijos de espacio de nombres,
// hrefs relativos y absolutos, codificaciones y &amp;, como los servidores reales.
import http from 'node:http';
import fs from 'node:fs';

const PORT = 47871;
const log = process.argv[2];
const write = (e) => { if (log) fs.appendFileSync(log, JSON.stringify(e) + '\n'); };
const AUTH = 'Basic ' + Buffer.from('ivan:contraseña ñ').toString('base64');

// Árbol: carpeta → [nombre, es carpeta, tamaño, estilo del href]
const tree = {
  '/dav/': [['Lúa Vega', true], ['Suelto - Sin álbum.mp3', false, 1234], ['léeme.txt', false, 9]],
  '/dav/Lúa Vega/': [['Luz de Neón (2021)', true], ['Otros & Más', true]],
  '/dav/Lúa Vega/Luz de Neón (2021)/': [['01 - Intro.flac', false, 5000], ['02 Canción ñ.mp3', false, 4000], ['03 - Otro Artista - Título.ogg', false, 3000], ['cover.JPG', false, 100], ['notas.txt', false, 5], ['10_Final.FLAC', false, 2000]],
  '/dav/Lúa Vega/Otros & Más/': [['Folder.png', false, 50], ['1.Pista uno.m4a', false, 10], ['Sin número.wma', false, 20], ['x.webm', false, 30], ['profunda', true]],
  '/dav/Lúa Vega/Otros & Más/profunda/': [['999 - Muy Dentro.opus', false, 1]],
  '/pub/': [['Público', true], ['raíz.wav', false, 44]],
  '/pub/Público/': [['01 Abierta.mp3', false, 77], ['album.webp', false, 8]],
};

const enc = (p) => p.split('/').map(encodeURIComponent).join('/');
function href(dir, name, isDir, i) {
  const p = dir + name + (isDir ? '/' : '');
  // Cada tercera entrada lleva la URL entera; otra, & como &amp; sin codificar; el resto, codificada.
  if (i % 3 === 1) return `http://127.0.0.1:${PORT}${enc(p)}`;
  if (i % 3 === 2) return p.replace(/&/g, '&amp;').replace(/ /g, '%20');
  return enc(p);
}

function multistatus(dir) {
  const items = [[dir.split('/').slice(-2, -1)[0], true, 0, true], ...tree[dir]];
  const ns = dir.startsWith('/pub') ? '' : dir.length % 2 ? 'D:' : 'd:';
  const body = items.map(([name, isDir, size, self], i) => {
    const h = self ? dir : href(dir, name, isDir, i);
    const rt = isDir ? `<${ns}resourcetype><${ns}collection/></${ns}resourcetype>` : `<${ns}resourcetype/>`;
    const len = isDir ? '' : `<${ns}getcontentlength>${size}</${ns}getcontentlength>`;
    return `<${ns}response><${ns}href>${h}</${ns}href><${ns}propstat><${ns}prop>${rt}${len}<${ns}getlastmodified>Mon, 01 Jan 2024 00:00:00 GMT</${ns}getlastmodified></${ns}prop><${ns}status>HTTP/1.1 200 OK</${ns}status></${ns}propstat></${ns}response>`;
  }).join('\n');
  const xmlns = ns ? ` xmlns:${ns.slice(0, -1)}="DAV:"` : ' xmlns="DAV:"';
  return `<?xml version="1.0" encoding="utf-8"?>\n<${ns}multistatus${xmlns}>\n${body}\n</${ns}multistatus>`;
}

http.createServer((req, res) => {
  let raw = '';
  req.on('data', (d) => { raw += d; });
  req.on('end', () => {
    const p = decodeURIComponent(new URL(req.url, 'http://x').pathname);
    write({ method: req.method, path: p, depth: req.headers.depth || null, auth: req.headers.authorization || null, type: req.headers['content-type'] || null, body: raw });
    if (req.method !== 'PROPFIND') { res.writeHead(405); return res.end(); }
    if (p.startsWith('/dav/') && req.headers.authorization !== AUTH) { res.writeHead(401, { 'WWW-Authenticate': 'Basic' }); return res.end(); }
    if (!tree[p]) { res.writeHead(404); return res.end(); }
    res.writeHead(207, { 'Content-Type': 'application/xml; charset=utf-8' });
    res.end(multistatus(p));
  });
}).listen(PORT, '127.0.0.1', () => console.log(`PORT ${PORT}`));
