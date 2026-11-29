// La ventana oculta de YouTube (ADR-030): src/yt.js tal cual, con youtubei.js en su versión para
// navegador y el fetch hecho por Rust. Rust llama a window.__ytCall(id, nombre, args) y recibe la
// respuesta por invoke('yt_reply').
import { Platform } from 'youtubei.js';
import * as yt from '/src/yt.js';

const { invoke } = window.__TAURI__.core;

// Los mensajes de yt.js (console.log/warn/error) al registro de la app, como en Electron.
for (const level of ['log', 'warn', 'error']) {
  const orig = console[level].bind(console);
  console[level] = (...a) => { orig(...a); window.__ytLog?.(`[${level}] ` + a.map((x) => (typeof x === 'string' ? x : x?.message || JSON.stringify(x))).join(' ')); };
}

// Las mismas cabeceras que en Node (User-Agent, Origin…): HTTPClient las pone si server es true.
Platform.shim.server = true;

// ------------------------------------------------------------------ fetch por Rust
const b64 = (u8) => { let s = ''; for (let i = 0; i < u8.length; i += 0x8000) s += String.fromCharCode.apply(null, u8.subarray(i, i + 0x8000)); return btoa(s); };
const unb64 = (s) => { const bin = atob(s); const u8 = new Uint8Array(bin.length); for (let i = 0; i < bin.length; i++) u8[i] = bin.charCodeAt(i); return u8; };
async function bodyBytes(body) {
  if (body == null) return null;
  if (typeof body === 'string') return new TextEncoder().encode(body);
  if (body instanceof URLSearchParams) return new TextEncoder().encode(body.toString());
  if (body instanceof ArrayBuffer) return new Uint8Array(body);
  if (ArrayBuffer.isView(body)) return new Uint8Array(body.buffer, body.byteOffset, body.byteLength);
  if (body instanceof Blob) return new Uint8Array(await body.arrayBuffer());
  return new TextEncoder().encode(String(body));
}
function headerPairs(h) {
  if (!h) return [];
  if (h instanceof Headers) return [...h.entries()];
  if (Array.isArray(h)) return h.map(([k, v]) => [String(k), String(v)]);
  return Object.entries(h).map(([k, v]) => [k, String(v)]);
}
// Las cabeceras de un objeto Headers suelto llegan enteras (Cookie, User-Agent…); las de un
// Request, no: el navegador quita las prohibidas. Por eso van primero las de init.
// El IPC de Tauri también usa fetch (http://ipc.localhost/…): eso va al fetch original, o cada
// invoke volvería a llamar a este fetch sin fin.
const nativeFetch = globalThis.fetch.bind(globalThis);
globalThis.fetch = async function (input, init = {}) {
  const isReq = input instanceof Request;
  const url = typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url;
  if (/^(https?:\/\/ipc\.localhost|ipc:)/i.test(url)) return nativeFetch(input, init);
  const method = (init.method || (isReq ? input.method : 'GET')).toUpperCase();
  const headers = init.headers ? headerPairs(init.headers) : isReq ? headerPairs(input.headers) : [];
  let body = init.body !== undefined ? await bodyBytes(init.body) : null;
  if (body == null && isReq && method !== 'GET' && method !== 'HEAD') body = new Uint8Array(await input.clone().arrayBuffer());
  const signal = init.signal || (isReq ? input.signal : null);
  if (signal?.aborted) throw new DOMException('This operation was aborted', 'AbortError');
  const call = invoke('yt_fetch', { req: { method, url, headers, body: body ? b64(body) : null, redirect: init.redirect || 'follow' } });
  const r = await (signal
    ? Promise.race([call, new Promise((_, rej) => signal.addEventListener('abort', () => rej(new DOMException('This operation was aborted', 'AbortError')), { once: true }))])
    : call);
  if (r.error) throw new TypeError('fetch failed');
  const noBody = r.status === 204 || r.status === 205 || r.status === 304 || method === 'HEAD';
  const res = new Response(noBody ? null : unb64(r.body), { status: r.status, statusText: r.statusText || '', headers: r.headers });
  Object.defineProperty(res, 'url', { value: r.url || url });
  Object.defineProperty(res, 'redirected', { value: !!r.redirected });
  return res;
};

// ------------------------------------------------------------------ llamadas desde Rust
// Los mismos manejadores que main.js para cada canal de YouTube.
const calls = {
  configure: (opts) => yt.configure(opts),
  blockStatus: () => yt.blockStatus(),
  home: () => yt.home(),
  search: (q, type) => yt.search(q, type),
  suggestions: (q) => yt.suggestions(q),
  album: (id) => yt.album(id),
  playlist: (id) => yt.playlist(id),
  artist: (id) => yt.artist(id),
  upNext: (id) => yt.upNext(id),
  resolveStream: (id, opts) => yt.resolveStream(id, opts),
  streamInfo: (id) => yt.streamInfo(id),
  signedIn: () => yt.signedIn(),
  account: async () => (yt.signedIn() ? await yt.accountInfo() : null),
  accountInfo: () => yt.accountInfo(),
  library: () => yt.library(),
  history: () => yt.history(),
  rate: (id, value) => yt.rate(id, value),
  accountPlaylists: async () => (yt.signedIn() ? yt.accountPlaylists() : []),
  addToAccountPlaylist: (id, ids) => yt.addToAccountPlaylist(id, ids),
  deleteAccountPlaylist: (id) => yt.deleteAccountPlaylist(id),
  renameAccountPlaylist: (id, name) => yt.renameAccountPlaylist(id, name),
  sendFeedback: (token) => yt.sendFeedback(token),
  createAccountPlaylist: (title, ids) => yt.createAccountPlaylist(title, ids || [], { description: 'Creada con BitChord' }),
  searchSongs: (q) => yt.searchSongs(q),
  ytLyrics: (id) => yt.ytLyrics(id),
  markRefused: (id, client) => yt.markRefused(id, client),
  // `yt.client()` al arrancar, como main.js (calienta la sesión de YouTube).
  warm: () => yt.client().then(() => true),
};
// Los PO tokens los genera Rust con BotGuard (src/potoken.js → rust/app/src/potoken.rs).
yt.setPoTokenProvider({ tokensFor: (videoId) => invoke('yt_potoken', { videoId }) });
// Los valores van como JSON: undefined no viaja, así que se marca.
const wire = (v) => (v === undefined ? { $undefined: true } : v);
const log = (m) => window.__ytLog?.(m);
window.__ytCall = (id, name, args) => {
  const fn = calls[name];
  const t0 = performance.now();
  log(`→ ${id} ${name}`);
  Promise.resolve()
    .then(() => { if (!fn) throw new Error('función desconocida: ' + name); return fn(...args); })
    .then(
      (value) => { log(`← ${id} ${name} ok (${Math.round(performance.now() - t0)} ms)`); return invoke('yt_reply', { id, ok: true, value: wire(value) }); },
      (e) => { log(`← ${id} ${name} error (${Math.round(performance.now() - t0)} ms): ${e?.message || e}`); return invoke('yt_reply', { id, ok: false, value: String(e?.message || e) }); },
    )
    .catch((e) => log(`yt_reply falló: ${e?.message || e}`));
};
yt.setBlockListener((st) => invoke('yt_event', { event: 'yt-status', payload: st }).catch(() => {}));
log('host.js listo');
invoke('yt_ready').catch((e) => log('yt_ready falló: ' + (e?.message || e)));
