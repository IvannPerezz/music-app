// Casos de src/mux/ (WebM Opus → Ogg Opus, etiquetas MP4): genera entradas sintéticas y lo que
// devuelve el JS para cada una, en la carpeta de argv[2]. rust/app/src/mux.rs se compara con eso
// (test `js_outputs`, con BITCHORD_MUX_DIR=<carpeta>). Math.random fijo: el número de serie Ogg.
// Uso (desde la raíz del repo): node rust/app-cases/fixtures/mux-cases.mjs <carpeta>
import fs from 'node:fs';
import path from 'node:path';
import { webmToOggOpus, demuxWebmOpus } from '../../../src/mux/webm-opus.js';
import { tagMp4 } from '../../../src/mux/mp4-tag.js';

const out = process.argv[2];
fs.rmSync(out, { recursive: true, force: true });
fs.mkdirSync(out, { recursive: true });
Math.random = () => 0.123456789;

// Bytes pseudoaleatorios deterministas.
let seed = 7;
const rnd = (n) => { const b = Buffer.alloc(n); for (let i = 0; i < n; i++) { seed = (seed * 1103515245 + 12345) & 0x7fffffff; b[i] = seed >> 16; } return b; };

// ------------------------------------------------------------------ WebM
const vint = (n) => { // tamaño EBML con el menor número de bytes
  for (let len = 1; len <= 8; len++) if (n < 2 ** (7 * len) - 1) { const b = Buffer.alloc(len); let v = n; for (let i = len - 1; i >= 0; i--) { b[i] = v % 256; v = Math.floor(v / 256); } b[0] |= 0x80 >> (len - 1); return b; }
  throw new Error('grande');
};
const idBytes = (id) => { const h = id.toString(16); return Buffer.from(h.length % 2 ? '0' + h : h, 'hex'); };
const el = (id, ...body) => { const b = Buffer.concat(body.map((x) => (Buffer.isBuffer(x) ? x : Buffer.from(x)))); return Buffer.concat([idBytes(id), vint(b.length), b]); };
const unknownEl = (id, ...body) => Buffer.concat([idBytes(id), Buffer.from([0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]), ...body]);
const uint = (n, len = 2) => { const b = Buffer.alloc(len); b.writeUIntBE(n, 0, len); return b; };
const opusHead = Buffer.concat([Buffer.from('OpusHead'), Buffer.from([1, 2]), uint(312, 2).reverse(), Buffer.from([0x80, 0xbb, 0, 0]), Buffer.from([0, 0, 0])]);
const pkt = (toc, n, extra = null) => Buffer.concat([Buffer.from([toc]), ...(extra != null ? [Buffer.from([extra])] : []), rnd(n)]);

function block(id, packets, lacing) {
  const head = Buffer.concat([vint(1), uint(0, 2)]);
  if (lacing === 0) return el(id, head, Buffer.from([0x80]), packets[0]);
  const flags = Buffer.from([0x80 | (lacing << 1)]);
  const count = Buffer.from([packets.length - 1]);
  let sizes = Buffer.alloc(0);
  if (lacing === 1) sizes = Buffer.concat(packets.slice(0, -1).map((p) => { const a = []; let n = p.length; while (n >= 255) { a.push(255); n -= 255; } a.push(n); return Buffer.from(a); }));
  if (lacing === 3) {
    const parts = [vint(packets[0].length)];
    for (let i = 1; i < packets.length - 1; i++) { const d = packets[i].length - packets[i - 1].length; parts.push(vint(d + 63)); } // bias de 1 byte: 2^6 - 1
    sizes = Buffer.concat(parts);
  }
  return el(id, head, flags, count, sizes, ...packets);
}

function webm({ unknownSegment = false, codecDelay = true, packets }) {
  const ebml = el(0x1a45dfa3, el(0x4286, uint(1, 1)), el(0x4282, 'webm'));
  const track = el(0xae, el(0xd7, uint(1, 1)), el(0x86, 'A_OPUS'), el(0x63a2, opusHead), ...(codecDelay ? [el(0x56aa, uint(6500, 2))] : []));
  const info = el(0x1549a966, el(0x2ad7b1, uint(1000000, 3)));
  const cues = el(0x1c53bb6b, rnd(20));
  const cluster = el(0x1f43b675, el(0xe7, uint(0, 2)), ...packets);
  const body = [info, el(0x1654ae6b, track), cluster, cues];
  return Buffer.concat([ebml, unknownSegment ? unknownEl(0x18538067, ...body) : el(0x18538067, ...body)]);
}

const P = [
  pkt(0xfc, 200), pkt(0xf8, 300), pkt(0x00, 50), pkt(0x0b, 40, 0x03), pkt(0x63, 600), pkt(0x7a, 10), pkt(0xff, 100, 0x05),
];
const big = pkt(0xfc, 70000);
const webms = {
  sin_lacing: webm({ packets: P.map((p) => block(0xa3, [p], 0)) }),
  xiph: webm({ packets: [block(0xa3, [P[0], P[1], P[4]], 1), block(0xa3, [P[2], P[3]], 1)] }),
  ebml: webm({ packets: [block(0xa3, [P[1], P[0], P[4], P[2]], 3)] }),
  fijo: webm({ packets: [block(0xa3, [pkt(0xfc, 80), pkt(0xfc, 80), pkt(0xfc, 80)], 2)] }),
  blockgroup: webm({ unknownSegment: true, codecDelay: false, packets: [el(0xa0, block(0xa1, [P[5]], 0)), block(0xa3, [P[6]], 0)] }),
  paginas: webm({ packets: [...Array.from({ length: 40 }, (_, i) => block(0xa3, [pkt(0xfc, 150 + i * 7)], 0)), block(0xa3, [big], 0), block(0xa3, [pkt(0xfc, 255)], 0), block(0xa3, [pkt(0xfc, 510)], 0)] }),
  sin_opus: Buffer.concat([el(0x1a45dfa3, el(0x4282, 'webm')), el(0x18538067, el(0x1654ae6b, el(0xae, el(0x86, 'A_VORBIS'), el(0x63a2, 'x'))))]),
};
const cover = { mime: 'image/jpeg', data: rnd(3000) };
fs.writeFileSync(path.join(out, 'webm-cover.bin'), cover.data);
const tagSets = {
  completo: { TITLE: 'Luz de Neón 🎵', ARTIST: ['Lúa Vega', 'Ñu', ''], ALBUM: 'Álbum', ALBUMARTIST: 'Lúa Vega', COMMENT: 'https://music.youtube.com/watch?v=x', LYRICS: '[00:01.00]hola\n[00:02.00]adiós' },
  vacio: { TITLE: '', ARTIST: [], ALBUM: undefined, ALBUMARTIST: null },
};

const cases = [];
for (const [name, buf] of Object.entries(webms)) {
  for (const [tn, tags] of Object.entries(tagSets)) {
    for (const withCover of [false, true]) {
      const id = `webm-${name}-${tn}${withCover ? '-portada' : ''}`;
      fs.writeFileSync(path.join(out, id + '.in'), buf);
      let res;
      try { res = { ok: webmToOggOpus(buf, tags, withCover ? cover : null).toString('base64') }; }
      catch (e) { res = { error: e.message }; }
      cases.push({ id, kind: 'webm', tags: Object.entries(tags).map(([k, v]) => [k, v === undefined ? null : v]), cover: withCover, ...res });
    }
  }
}
// demux: los paquetes y el retardo, para comparar por separado.
for (const [name, buf] of Object.entries(webms)) {
  try { const d = demuxWebmOpus(buf); cases.push({ id: `demux-${name}`, kind: 'demux', input: `webm-${name}-completo.in`, packets: d.packets.map((p) => p.length), codecDelay: d.codecDelay, head: d.opusHead.toString('base64') }); }
  catch (e) { cases.push({ id: `demux-${name}`, kind: 'demux', input: `webm-${name}-completo.in`, error: e.message }); }
}

// ------------------------------------------------------------------ MP4
const box = (type, ...p) => { const b = Buffer.concat(p.map((x) => (Buffer.isBuffer(x) ? x : Buffer.from(x, 'latin1')))); const h = Buffer.alloc(8); h.writeUInt32BE(b.length + 8); h.write(type, 4, 'latin1'); return Buffer.concat([h, b]); };
const full = (type, v, f, ...p) => { const vf = Buffer.alloc(4); vf.writeUInt32BE((v << 24) | f); return box(type, vf, ...p); };
const stco = (offs) => full('stco', 0, 0, uint(offs.length, 4), ...offs.map((o) => uint(o, 4)));
const co64 = (offs) => { const b = Buffer.alloc(8 * offs.length); offs.forEach((o, i) => b.writeBigUInt64BE(BigInt(o), i * 8)); return full('co64', 0, 0, uint(offs.length, 4), b); };
const trak = (chunk) => box('trak', box('tkhd', rnd(20)), box('edts', box('elst', rnd(8))), box('mdia', box('mdhd', rnd(12)), box('minf', box('smhd', rnd(8)), box('stbl', box('stsd', rnd(16)), chunk))));
const ftyp = box('ftyp', 'M4A ', uint(0, 4), 'isomM4A ');
function mp4({ moovFirst = true, use64 = false, oldUdta = true, big = false }) {
  const mdat = box('mdat', rnd(5000));
  const moovFor = (base) => box('moov', box('mvhd', rnd(100)), ...(oldUdta ? [box('udta', box('meta', rnd(40)))] : []), trak((use64 ? co64 : stco)([base, base + 1000, base + 4000, 3])));
  if (moovFirst) {
    const probe = moovFor(0);
    const base = ftyp.length + probe.length + 8;
    return Buffer.concat([ftyp, moovFor(base), mdat]);
  }
  const base = ftyp.length + 8;
  const tail = big ? (() => { const h = Buffer.alloc(16); h.writeUInt32BE(1); h.write('free', 4, 'latin1'); h.writeBigUInt64BE(16n + 30n, 8); return Buffer.concat([h, rnd(30)]); })() : Buffer.alloc(0);
  return Buffer.concat([ftyp, mdat, moovFor(base), tail]);
}
function fragmented() {
  const moov = box('moov', box('mvhd', rnd(100)), box('mvex', box('trex', rnd(24))), trak(stco([])));
  const base = ftyp.length + moov.length + 200;
  const tfhd = (flags, off) => { const b = Buffer.alloc(flags & 1 ? 12 : 4); b.writeUInt32BE(1); if (flags & 1) b.writeBigUInt64BE(BigInt(off), 4); return full('tfhd', 0, flags, b); };
  const moof = box('moof', box('mfhd', rnd(8)), box('traf', tfhd(1, base), box('trun', rnd(16))), box('traf', tfhd(0, 0)));
  const mdat0 = Buffer.alloc(8); mdat0.writeUInt32BE(0); mdat0.write('mdat', 4, 'latin1');
  return Buffer.concat([ftyp, moov, moof, mdat0, rnd(700)]);
}
const mp4s = { normal: mp4({}), co64: mp4({ use64: true }), moov_al_final: mp4({ moovFirst: false, big: true }), sin_udta: mp4({ oldUdta: false }), fragmentado: fragmented(), sin_moov: Buffer.concat([ftyp, box('mdat', rnd(50))]) };
const mp4Tags = {
  completo: { title: 'Canción ñ 🎵', artist: 'Lúa Vega, Ñu', album: 'Álbum', albumArtist: 'Lúa Vega', comment: 'https://music.youtube.com/watch?v=x', lyrics: '[00:01.00]hola', encoder: 'BitChord Desktop', date: '2021', genre: 'Pop', track: 3, trackTotal: 12 },
  minimo: { title: 'Solo título', artist: '', album: '' },
};
for (const [name, buf] of Object.entries(mp4s)) {
  for (const [tn, tags] of Object.entries(mp4Tags)) {
    for (const cov of [null, { mime: 'image/jpeg', data: rnd(500) }, { mime: 'image/png', data: rnd(400) }]) {
      const id = `mp4-${name}-${tn}-${cov ? cov.mime.split('/')[1] : 'sin'}`;
      fs.writeFileSync(path.join(out, id + '.in'), buf);
      if (cov) fs.writeFileSync(path.join(out, id + '.cover'), cov.data);
      let res;
      try { res = { ok: tagMp4(buf, tags, cov).toString('base64') }; } catch (e) { res = { error: e.message }; }
      cases.push({ id, kind: 'mp4', tags, cover: cov ? cov.mime : null, ...res });
    }
  }
}
fs.writeFileSync(path.join(out, 'cases.json'), JSON.stringify(cases));
console.log(`${cases.length} casos en ${out}`);
