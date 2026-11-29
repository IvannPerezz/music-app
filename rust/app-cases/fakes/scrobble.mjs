// ListenBrainz y Last.fm falsos (ADR-029). Escribe «PORT <n>» al arrancar y guarda cada petición
// recibida, en una línea JSON, en el archivo de argv[2]. Lo que depende de la hora (listened_at,
// timestamp) sale como "<ts>", y la firma de Last.fm como "ok"/"mal" (se comprueba aquí).
import http from 'node:http';
import crypto from 'node:crypto';
import fs from 'node:fs';

const log = process.argv[2];
const KEY = 'clave-prueba', SECRET = 'secreto-prueba';
const write = (e) => { if (log) fs.appendFileSync(log, JSON.stringify(e) + '\n'); };
const send = (res, status, body) => { res.writeHead(status, { 'Content-Type': 'application/json' }); res.end(JSON.stringify(body)); };
const isTs = (v) => /^\d{10}$/.test(String(v)) && Math.abs(Number(v) - Date.now() / 1000) < 3600;

http.createServer((req, res) => {
  let raw = '';
  req.on('data', (d) => { raw += d; });
  req.on('end', () => {
    const u = new URL(req.url, 'http://x');
    if (u.pathname.startsWith('/1/')) {
      const auth = req.headers.authorization || '';
      let body = null;
      try { body = raw ? JSON.parse(raw) : null; } catch { body = raw; }
      for (const p of body?.payload || []) if (isTs(p.listened_at)) p.listened_at = '<ts>';
      write({ svc: 'listenbrainz', method: req.method, path: u.pathname, auth, type: req.headers['content-type'] || null, body });
      if (u.pathname === '/1/validate-token') return send(res, 200, auth === 'Token buen-token' ? { valid: true, user_name: 'prueba', code: 200 } : { valid: false, code: 200 });
      if (u.pathname === '/1/submit-listens') return auth === 'Token buen-token' ? send(res, 200, { status: 'ok' }) : send(res, 401, { error: 'token' });
      return send(res, 404, {});
    }
    if (u.pathname === '/2.0/') {
      const params = Object.fromEntries(req.method === 'POST' ? new URLSearchParams(raw) : u.searchParams);
      const keys = Object.keys(params).filter((k) => k !== 'format' && k !== 'callback' && k !== 'api_sig').sort();
      const sig = crypto.createHash('md5').update(keys.map((k) => k + params[k]).join('') + SECRET, 'utf8').digest('hex');
      const shown = { ...params, api_sig: params.api_sig === sig ? 'ok' : 'mal' };
      if (isTs(shown.timestamp)) shown.timestamp = '<ts>';
      write({ svc: 'lastfm', method: req.method, type: req.headers['content-type'] || null, params: shown });
      if (params.api_key !== KEY) return send(res, 403, { error: 10, message: 'Invalid API key' });
      if (params.api_sig !== sig) return send(res, 403, { error: 13, message: 'Invalid method signature supplied' });
      switch (params.method) {
        case 'auth.getToken': return send(res, 200, { token: 'tok123' });
        case 'auth.getSession': return params.token === 'tok123' ? send(res, 200, { session: { key: 'sk-nueva', name: 'Prueba ñ' } }) : send(res, 403, { error: 4, message: 'Invalid authentication token' });
        case 'track.updateNowPlaying': return send(res, 200, { nowplaying: {} });
        case 'track.scrobble': return send(res, 200, { scrobbles: { '@attr': { accepted: 1 } } });
        default: return send(res, 400, { error: 3, message: 'Invalid Method' });
      }
    }
    send(res, 404, {});
  });
}).listen(0, '127.0.0.1', function () { console.log(`PORT ${this.address().port}`); });
