// Prototipo (d), segunda parte: ¿sirve el PO token generado en Tauri?
// Pide el /player del cliente WEB con y sin el token, como src/yt.js, y lee el audio a 2,5 MiB:
// sin un token válido, googlevideo corta a ~1 MiB.
// Uso (desde la raíz del repo, tras `npm ci`): node rust/prototypes/probe/validate.mjs <token.json>
import { Innertube, Platform, YT } from 'youtubei.js';
import vm from 'node:vm';
import fs from 'node:fs';

Platform.shim.eval = (data) => vm.runInNewContext(
  `(function () {\n${data.output}\n})()`,
  { URL, URLSearchParams, TextEncoder, TextDecoder, atob, btoa },
  { timeout: 5000 },
);

const WEB_UA = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36';
const headers = { 'User-Agent': WEB_UA, Origin: 'https://www.youtube.com', Referer: 'https://www.youtube.com/' };
const { videoId, token } = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
const yt = await Innertube.create({ retrieve_player: true });

async function attempt(client, withToken) {
  const payload = {
    videoId, racyCheckOk: true, contentCheckOk: true,
    playbackContext: { contentPlaybackContext: { vis: 0, splay: false, lactMilliseconds: '-1', signatureTimestamp: yt.session.player?.signature_timestamp } },
    client,
    ...(withToken ? { serviceIntegrityDimensions: { poToken: token } } : {}),
  };
  const info = new YT.VideoInfo([await yt.actions.execute('/player', payload)], yt.actions, 'probe');
  const ps = info.playability_status;
  if (ps?.status !== 'OK') return `playability ${ps?.status}: ${ps?.reason || ''}`;
  const f = (info.streaming_data?.adaptive_formats || []).filter((x) => x.has_audio && !x.has_video)
    .sort((a, b) => (b.bitrate || 0) - (a.bitrate || 0))[0];
  if (!f) return 'sin formato de audio';
  let url = await f.decipher(yt.session.player);
  if (withToken) { const u = new URL(url); u.searchParams.set('pot', token); url = u.toString(); }
  const size = Number(f.content_length) || Number(new URL(url).searchParams.get('clen'));
  const start = Math.min(Math.round(2.5 * 1024 * 1024), size - 16 * 1024 - 1);
  const res = await fetch(url, { headers: { ...headers, Range: `bytes=${start}-${start + 1024 * 1024 - 1}` } });
  let got = 0;
  if (res.ok) for await (const part of res.body) { got += part.length; if (got >= 16 * 1024) break; }
  return `HTTP ${res.status} en el byte ${start} de ${size}, ${got} bytes recibidos -> ${res.ok && got >= 16 * 1024 ? 'SIRVE' : 'NO SIRVE'}`;
}

console.log(`vídeo ${videoId}, token de ${Buffer.from(token, 'base64url').length} bytes`);
// Los clientes con `pot: true` de CLIENTS en src/yt.js.
for (const client of ['YTMUSIC', 'WEB', 'MWEB']) {
  for (const withToken of [false, true]) {
    const r = await attempt(client, withToken).catch((e) => 'error: ' + e.message);
    console.log(`${client.padEnd(8)} ${withToken ? 'con token' : 'sin token'}: ${r}`);
  }
}
process.exit(0);
