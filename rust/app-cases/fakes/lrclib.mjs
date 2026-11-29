// lrclib falso para las pruebas de letras (ADR-029). Escribe «PORT <n>» al arrancar.
// Cada canción de prueba (track_name) cubre un camino de src/lyrics.js → lrclib(); las letras que
// devuelve llevan la consulta recibida, así que también se compara cómo se arma la URL.
import http from 'node:http';

const send = (res, status, body, type = 'application/json') => { res.writeHead(status, { 'Content-Type': type }); res.end(typeof body === 'string' ? body : JSON.stringify(body)); };

http.createServer((req, res) => {
  const u = new URL(req.url, 'http://x');
  const q = u.search.slice(1);
  const name = u.searchParams.get('track_name') || '';
  const isGet = u.pathname === '/api/get';
  const isSearch = u.pathname === '/api/search';
  if (!isGet && !isSearch) return send(res, 404, { error: 'ruta' });
  const echo = `[00:00.00]${u.pathname}?${q}\n[00:01.50]agente: ${req.headers['user-agent']}`;
  switch (name) {
    case 'Sync':
      return isGet ? send(res, 200, { syncedLyrics: echo, plainLyrics: 'solo texto' }) : send(res, 500, '');
    case 'Plain':
      return isGet ? send(res, 200, { syncedLyrics: null, plainLyrics: echo, instrumental: false }) : send(res, 500, '');
    case 'Instr':
      return isGet ? send(res, 200, { instrumental: true, syncedLyrics: echo }) : send(res, 500, '');
    case 'Vacío ñ & co/x':
      // get sin letra → búsqueda: gana la sincronizada con duración cercana (±4 s).
      if (isGet) return send(res, 200, { syncedLyrics: null, plainLyrics: '', instrumental: false });
      return send(res, 200, [
        { id: 1, duration: 300, syncedLyrics: 'lejos' },
        { id: 2, duration: 101, plainLyrics: 'cerca, solo texto' },
        { id: 3, duration: 104, syncedLyrics: echo },
        { id: 4, duration: 100, syncedLyrics: 'cerca pero después' },
      ]);
    case 'SoloPlain':
      if (isGet) return send(res, 404, { code: 404 });
      return send(res, 200, [{ id: 1, duration: 500, syncedLyrics: 'lejos' }, { id: 2, plainLyrics: echo }]);
    case 'NoHay':
      return isGet ? send(res, 404, { code: 404 }) : send(res, 200, []);
    case 'Limite':
      return send(res, 429, { message: 'Too Many Requests' });
    case 'NoJson':
      return isGet ? send(res, 200, '<html>no es json</html>', 'text/html') : send(res, 200, { no: 'es un array' });
    case 'Lejos':
      return isGet ? send(res, 404, '') : send(res, 200, [{ duration: 50, syncedLyrics: 'x' }, { duration: 200, plainLyrics: 'y' }]);
    default:
      return send(res, 200, { syncedLyrics: echo });
  }
}).listen(0, '127.0.0.1', function () { console.log(`PORT ${this.address().port}`); });
