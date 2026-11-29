// Genera la biblioteca de prueba de la música local (ADR-028): FLAC y WAV con etiquetas, en
// rust/app-cases/fixtures/audio-lib. Los FLAC van sin comprimir (subtramas «verbatim»), que es
// FLAC válido y no necesita codificador.
// Uso: node rust/app-cases/fixtures/make-audio.mjs
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const out = path.join(path.dirname(fileURLToPath(import.meta.url)), 'audio-lib');

// ------------------------------------------------------------------ utilidades
const u32be = (n) => { const b = Buffer.alloc(4); b.writeUInt32BE(n >>> 0); return b; };
const u32le = (n) => { const b = Buffer.alloc(4); b.writeUInt32LE(n >>> 0); return b; };
const u16le = (n) => { const b = Buffer.alloc(2); b.writeUInt16LE(n); return b; };
const u24be = (n) => Buffer.from([(n >> 16) & 255, (n >> 8) & 255, n & 255]);

function crc8(buf) {
  let c = 0;
  for (const byte of buf) { c ^= byte; for (let i = 0; i < 8; i++) c = c & 0x80 ? ((c << 1) ^ 0x07) & 0xff : (c << 1) & 0xff; }
  return c;
}
function crc16(buf) {
  let c = 0;
  for (const byte of buf) { c ^= byte << 8; for (let i = 0; i < 8; i++) c = c & 0x8000 ? ((c << 1) ^ 0x8005) & 0xffff : (c << 1) & 0xffff; }
  return c;
}

/** Muestras enteras de una onda (por canal), con una frecuencia distinta en cada canal. */
function samples({ rate, seconds, channels, bits }) {
  const n = Math.round(rate * seconds);
  const amp = (2 ** (bits - 1) - 1) * 0.2;
  return Array.from({ length: channels }, (_, ch) => Int32Array.from({ length: n }, (_, i) => Math.round(Math.sin((2 * Math.PI * (440 + 110 * ch) * i) / rate) * amp)));
}

// Una JPEG mínima de 1×1 (válida) para las carátulas.
const JPEG = Buffer.from('/9j/4AAQSkZJRgABAQEASABIAAD/2wBDAP//////////////////////////////////////////////////////////////////////////////////////wgALCAABAAEBAREA/8QAFBABAAAAAAAAAAAAAAAAAAAAAP/aAAgBAQABPxA=', 'base64');

// ------------------------------------------------------------------ FLAC
function flac({ rate = 44100, channels = 2, bits = 16, seconds = 3, tags = null, picture = false }) {
  const ch = samples({ rate, seconds, channels, bits });
  const total = ch[0].length;
  const block = 4096;
  const blocks = [];
  // STREAMINFO
  const si = Buffer.alloc(34);
  si.writeUInt16BE(block, 0); si.writeUInt16BE(block, 2);
  // tamaños de trama mínimo y máximo: 0 = desconocido
  const packed = (BigInt(rate) << 44n) | (BigInt(channels - 1) << 41n) | (BigInt(bits - 1) << 36n) | BigInt(total);
  si.writeBigUInt64BE(packed, 10);
  blocks.push([0, si]);
  if (tags) {
    const vendor = Buffer.from('BitChord pruebas');
    const items = tags.map(([k, v]) => Buffer.from(`${k}=${v}`, 'utf8'));
    blocks.push([4, Buffer.concat([u32le(vendor.length), vendor, u32le(items.length), ...items.flatMap((b) => [u32le(b.length), b])])]);
  }
  if (picture) {
    const mime = Buffer.from('image/jpeg'), desc = Buffer.from('Portada');
    blocks.push([6, Buffer.concat([u32be(3), u32be(mime.length), mime, u32be(desc.length), desc, u32be(1), u32be(1), u32be(24), u32be(0), u32be(JPEG.length), JPEG])]);
  }
  const meta = blocks.map(([type, data], i) => Buffer.concat([Buffer.from([(i === blocks.length - 1 ? 0x80 : 0) | type]), u24be(data.length), data]));
  const rateCode = { 44100: 9, 48000: 10, 96000: 11 }[rate];
  const sizeCode = { 16: 4, 24: 6 }[bits];
  const frames = [];
  for (let f = 0, start = 0; start < total; f++, start += block) {
    const len = Math.min(block, total - start);
    const head = [0xff, 0xf8, ((len === block ? 12 : 7) << 4) | rateCode, ((channels - 1) << 4) | (sizeCode << 1), f];
    if (len !== block) head.push(((len - 1) >> 8) & 255, (len - 1) & 255);
    const hb = Buffer.from(head);
    const parts = [hb, Buffer.from([crc8(hb)])];
    for (let c = 0; c < channels; c++) {
      const sub = Buffer.alloc(1 + len * (bits / 8));
      sub[0] = 0x02; // subtrama verbatim
      for (let i = 0; i < len; i++) {
        if (bits === 16) sub.writeInt16BE(ch[c][start + i], 1 + i * 2);
        else sub.writeIntBE(ch[c][start + i], 1 + i * 3, 3);
      }
      parts.push(sub);
    }
    const body = Buffer.concat(parts);
    const crc = Buffer.alloc(2); crc.writeUInt16BE(crc16(body));
    frames.push(body, crc);
  }
  return Buffer.concat([Buffer.from('fLaC'), ...meta, ...frames]);
}

// ------------------------------------------------------------------ WAV
function wav({ rate = 22050, channels = 1, bits = 16, seconds = 2, info = null }) {
  const ch = samples({ rate, seconds, channels, bits });
  const n = ch[0].length;
  const data = Buffer.alloc(n * channels * 2);
  for (let i = 0; i < n; i++) for (let c = 0; c < channels; c++) data.writeInt16LE(ch[c][i], (i * channels + c) * 2);
  const fmt = Buffer.concat([u16le(1), u16le(channels), u32le(rate), u32le(rate * channels * 2), u16le(channels * 2), u16le(bits)]);
  const chunks = [Buffer.concat([Buffer.from('fmt '), u32le(fmt.length), fmt])];
  if (info) {
    const subs = info.map(([id, text]) => {
      let s = Buffer.concat([Buffer.from(text, 'utf8'), Buffer.from([0])]);
      const pad = s.length % 2 ? Buffer.from([0]) : Buffer.alloc(0);
      return Buffer.concat([Buffer.from(id), u32le(s.length), s, pad]);
    });
    const list = Buffer.concat([Buffer.from('INFO'), ...subs]);
    chunks.push(Buffer.concat([Buffer.from('LIST'), u32le(list.length), list]));
  }
  chunks.push(Buffer.concat([Buffer.from('data'), u32le(data.length), data]));
  const body = Buffer.concat([Buffer.from('WAVE'), ...chunks]);
  return Buffer.concat([Buffer.from('RIFF'), u32le(body.length), body]);
}

// ------------------------------------------------------------------ biblioteca
const files = {
  'Lúa Vega/Luz de Neón (2021)/01 Intro.flac': flac({ tags: [['TITLE', 'Intro'], ['ARTIST', 'Lúa Vega'], ['ALBUM', 'Luz de Neón'], ['TRACKNUMBER', '1'], ['TRACKTOTAL', '3'], ['DATE', '2021'], ['GENRE', 'Pop']], picture: true }),
  'Lúa Vega/Luz de Neón (2021)/02 Luz de Neón.flac': flac({ seconds: 4, tags: [['TITLE', 'Luz de Neón 🎵'], ['ARTIST', 'Lúa Vega'], ['ARTIST', 'Ñu Feat.'], ['ALBUM', 'Luz de Neón'], ['TRACKNUMBER', '2'], ['TRACKTOTAL', '3'], ['DISCNUMBER', '1'], ['DATE', '2021-05-04'], ['GENRE', 'Pop'], ['GENRE', 'Electrónica'], ['REPLAYGAIN_TRACK_GAIN', '-6.50 dB'], ['REPLAYGAIN_TRACK_PEAK', '0.988'], ['REPLAYGAIN_ALBUM_GAIN', '-7.10 dB']], picture: true }),
  'Lúa Vega/Luz de Neón (2021)/10 Final.FLAC': flac({ rate: 48000, bits: 24, channels: 1, seconds: 2.5, tags: [['TITLE', 'Final'], ['ARTIST', 'Lúa Vega'], ['ALBUM', 'Luz de Neón'], ['TRACKNUMBER', '10']] }),
  'Lúa Vega/Luz de Neón (2021)/portada.jpg': JPEG,
  'Lúa Vega/Luz de Neón (2021)/notas.txt': Buffer.from('no es audio'),
  'Night Owls/sin etiquetas.flac': flac({ seconds: 1.5 }),
  'Night Owls/Grabación 2.wav': wav({ info: [['INAM', 'Grabación casera'], ['IART', 'Night Owls'], ['IPRD', 'Demos'], ['ITRK', '2'], ['ICRD', '2019'], ['IGNR', 'Rock']] }),
  'Night Owls/Grabación 10.wav': wav({ channels: 2, seconds: 1 }),
  'Night Owls/.oculta/no-debe-salir.flac': flac({ seconds: 1, tags: [['TITLE', 'Oculta']] }),
  'Night Owls/roto.flac': Buffer.from('fLaC esto no es un FLAC de verdad'),
  'Ánimo/Ñandú/ácido.flac': flac({ seconds: 1, tags: [['TITLE', 'ácido'], ['ARTIST', 'ángel'], ['ALBUM', 'Ñandú']] }),
  'Ánimo/Ñandú/Zeta.flac': flac({ seconds: 1, tags: [['TITLE', 'Zeta'], ['ARTIST', 'Ángel'], ['ALBUM', 'ñandú']] }),
};

fs.rmSync(out, { recursive: true, force: true });
for (const [rel, data] of Object.entries(files)) {
  const p = path.join(out, rel);
  fs.mkdirSync(path.dirname(p), { recursive: true });
  fs.writeFileSync(p, data);
}
console.log(`${Object.keys(files).length} archivos en ${out}`);
