// window.bc sobre Tauri (ADR-008): la misma superficie que preload.cjs, para que renderer/ no cambie.
// Se inyecta en la ventana principal antes de los scripts de la página.
(function () {
  if (window.bc) return;
  // Igual que la lista `channels` de preload.cjs.
  const channels = [
    'home', 'search', 'suggestions', 'album', 'playlist', 'artist', 'up-next', 'prefetch', 'refresh-stream', 'stream-info',
    'lyrics-providers', 'lyrics', 'settings-get', 'settings-set', 'settings-defaults',
    'account', 'login', 'login-cookie', 'logout', 'library', 'history', 'rate',
    'downloads', 'download', 'download-cancel', 'download-remove', 'download-show', 'choose-folder',
    'local-tracks', 'local-rescan', 'webdav-servers', 'webdav-add', 'webdav-test', 'webdav-remove', 'webdav-tracks', 'webdav-rescan', 'account-playlists', 'font-status', 'font-import', 'font-faces', 'config-export', 'config-open', 'config-apply', 'app-relaunch', 'gpu-start', 'spotify-status', 'spotify-connect', 'spotify-disconnect', 'spotify-playlists', 'spotify-link', 'spotify-view', 'spotify-unlink', 'spotify-sync', 'spotify-auto', 'canvas-for', 'listenbrainz-validate', 'lastfm-begin', 'lastfm-finish', 'lastfm-logout', 'yt-status', 'yt-covers', 'yt-playlist-add', 'yt-playlist-delete', 'yt-playlist-rename', 'yt-feedback', 'yt-playlist-create', 'yt-cover-data', 'yt-cover-remove', 'local-folders', 'local-folder-get', 'local-folder-rename', 'local-folder-cover-data', 'local-folder-cover-remove', 'local-folder-open', 'local-folder-rescan',
    'update-check', 'update-download', 'update-cancel', 'update-install', 'spicy-test', 'local-details',
  ];
  // Eventos main→renderer que preload.cjs deja escuchar.
  const events = ['command', 'downloads', 'local-scan', 'spotify-sync', 'yt-status', 'fullscreen', 'maximized', 'window-visible', 'update-progress'];

  const tauri = () => window.__TAURI__;
  const invoke = (cmd, payload) => tauri().core.invoke(cmd, payload);

  // Bytes: en Electron los Uint8Array cruzan el IPC tal cual; aquí viajan como {"$bytes": base64}.
  const toB64 = (u8) => { let s = ''; for (let i = 0; i < u8.length; i += 0x8000) s += String.fromCharCode.apply(null, u8.subarray(i, i + 0x8000)); return btoa(s); };
  const fromB64 = (b64) => { const s = atob(b64); const u8 = new Uint8Array(s.length); for (let i = 0; i < s.length; i++) u8[i] = s.charCodeAt(i); return u8; };
  const encode = (v) => {
    if (v instanceof Uint8Array) return { $bytes: toB64(v) };
    if (v instanceof ArrayBuffer) return { $bytes: toB64(new Uint8Array(v)) };
    if (ArrayBuffer.isView(v)) return { $bytes: toB64(new Uint8Array(v.buffer, v.byteOffset, v.byteLength)) };
    if (Array.isArray(v)) return v.map(encode);
    if (v && typeof v === 'object') { const o = {}; for (const k of Object.keys(v)) o[k] = encode(v[k]); return o; }
    return v;
  };
  const revive = (v) => {
    if (Array.isArray(v)) return v.map(revive);
    if (v && typeof v === 'object') {
      const keys = Object.keys(v);
      if (keys.length === 1 && keys[0] === '$bytes' && typeof v.$bytes === 'string') return fromB64(v.$bytes);
      for (const k of keys) v[k] = revive(v[k]);
    }
    return v;
  };

  // Canales con el sobre {ok, data, error}, como wrap() en main.js.
  const call = (ch) => (...args) => invoke('bc', { ch, args: encode(args) }).then(revive);
  // Canales que main.js registra con ipcMain.handle directamente: devuelven el valor tal cual.
  const raw = (ch) => (...args) => invoke('bc_raw', { ch, args: encode(args) }).then(revive);
  // ipcRenderer.send: sin respuesta.
  const send = (ch) => (arg) => { invoke('bc_send', { ch, arg: arg === undefined ? null : arg }).catch(() => {}); };

  const api = {};
  for (const ch of channels) api[ch.replace(/-(\w)/g, (_, c) => c.toUpperCase())] = call(ch);

  window.bc = Object.freeze({
    ...api,
    proxyPort: raw('proxy-port'),
    openLog: raw('open-log'),
    setFullscreen: (on) => raw('set-fullscreen')(on),
    windowControl: (what) => raw('window-control')(what),
    openExternal: (u) => raw('open-external')(u),
    appInfo: raw('app-info'),
    playerState: send('player-state'),
    setProgress: send('set-progress'),
    on: (ch, fn) => {
      if (!events.includes(ch)) return;
      tauri().event.listen(ch, (e) => fn(e.payload));
    },
    platform: 'win32',
  });
})();
