// Discord falso (ADR-029): una tubería con un nombre propio, para que la prueba nunca llegue al
// Discord de verdad. Escribe «VALUE <prefijo>» (lo que va en BITCHORD_DISCORD_PIPE) y guarda cada
// mensaje recibido en argv[2]. nonce, pid y las horas de la actividad salen como "<…>".
import net from 'node:net';
import fs from 'node:fs';

const log = process.argv[2];
const prefix = `bitchord-prueba-${process.pid}-ipc-`;
const write = (e) => { if (log) fs.appendFileSync(log, JSON.stringify(e) + '\n'); };
const frame = (op, data) => { const j = Buffer.from(JSON.stringify(data)); const h = Buffer.alloc(8); h.writeInt32LE(op, 0); h.writeInt32LE(j.length, 4); return Buffer.concat([h, j]); };

net.createServer((s) => {
  let buf = Buffer.alloc(0);
  s.on('data', (d) => {
    buf = Buffer.concat([buf, d]);
    while (buf.length >= 8) {
      const op = buf.readInt32LE(0), len = buf.readInt32LE(4);
      if (buf.length < 8 + len) break;
      let msg = null; try { msg = JSON.parse(buf.subarray(8, 8 + len).toString()); } catch { msg = String(buf.subarray(8, 8 + len)); }
      buf = buf.subarray(8 + len);
      if (msg && typeof msg === 'object') {
        if ('nonce' in msg) msg.nonce = '<nonce>';
        if (msg.args && 'pid' in msg.args) msg.args.pid = '<pid>';
        const ts = msg.args?.activity?.timestamps;
        if (ts) for (const k of Object.keys(ts)) ts[k] = typeof ts[k] === 'number' ? '<ts>' : ts[k];
      }
      write({ op, msg });
      if (op === 0) s.write(frame(1, { cmd: 'DISPATCH', evt: 'READY', data: { v: 1 } }));
    }
  });
  s.on('error', () => {});
}).listen(`\\\\?\\pipe\\${prefix}0`, () => console.log(`VALUE ${prefix}`));
