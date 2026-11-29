//! Port de `src/mux/`: Opus de WebM (YouTube) a `.opus` (Ogg) con etiquetas y carátula, y
//! etiquetas iTunes en `.m4a`, sin ffmpeg. Byte a byte como el JS (`fixtures/mux-cases.mjs`).
//!
//! La parte de WebM trabaja con posiciones `f64`, como los números de JS: en un archivo cortado
//! salen `NaN` y fracciones donde el JS los tiene, y `subarray` los trata igual.

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use serde_json::Value;

// ------------------------------------------------------------------ utilidades de JS

/// `buf[i]`: `None` es `undefined` (fuera de rango o índice no entero).
fn at(buf: &[u8], i: f64) -> Option<u8> {
    if i.is_nan() || i < 0.0 || i.fract() != 0.0 {
        return None;
    }
    buf.get(i as usize).copied()
}

/// `ToIntegerOrInfinity` + límites de `TypedArray.prototype.subarray`.
fn rel(i: f64, len: usize) -> usize {
    let len_f = len as f64;
    let x = if i.is_nan() { 0.0 } else { i.trunc() };
    let x = if x < 0.0 {
        (len_f + x).max(0.0)
    } else {
        x.min(len_f)
    };
    x as usize
}

/// `buf.subarray(s, e)`.
fn subarray(buf: &[u8], s: f64, e: f64) -> &[u8] {
    let (a, b) = (rel(s, buf.len()), rel(e, buf.len()));
    if b <= a {
        &buf[0..0]
    } else {
        &buf[a..b]
    }
}

/// `Math.min(a, b)` (con `NaN`, `NaN`).
fn js_min(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.min(b)
    }
}

// ------------------------------------------------------------------ EBML

const ID_SEGMENT: f64 = 0x1853_8067 as f64;
const ID_TRACKS: f64 = 0x1654_ae6b as f64;
const ID_TRACK_ENTRY: f64 = 0xae as f64;
const ID_CODEC_ID: f64 = 0x86 as f64;
const ID_CODEC_PRIVATE: f64 = 0x63a2 as f64;
const ID_CODEC_DELAY: f64 = 0x56aa as f64;
const ID_CLUSTER: f64 = 0x1f43_b675 as f64;
const ID_SIMPLE_BLOCK: f64 = 0xa3 as f64;
const ID_BLOCK_GROUP: f64 = 0xa0 as f64;
const ID_BLOCK: f64 = 0xa1 as f64;
const ID_INFO: f64 = 0x1549_a966 as f64;

fn is_master(id: f64) -> bool {
    [
        ID_SEGMENT,
        ID_TRACKS,
        ID_TRACK_ENTRY,
        ID_CLUSTER,
        ID_BLOCK_GROUP,
        ID_INFO,
    ]
    .contains(&id)
}

struct Vint {
    value: f64,
    len: f64,
    unknown: bool,
}

/// `readVint(buf, pos, keepMarker)`.
fn read_vint(buf: &[u8], pos: f64, keep_marker: bool) -> Result<Vint, String> {
    let first = at(buf, pos).ok_or("EOF")? as u32;
    let (mut len, mut mask) = (1u32, 0x80u32);
    while len <= 8 && first & mask == 0 {
        len += 1;
        mask >>= 1;
    }
    if len > 8 {
        return Err("bad vint".into());
    }
    let mut value = if keep_marker {
        first as f64
    } else {
        (first & (mask.wrapping_sub(1))) as f64
    };
    let mut all_ones = (first & mask.wrapping_sub(1)) == mask.wrapping_sub(1);
    for i in 1..len {
        match at(buf, pos + i as f64) {
            Some(b) => {
                value = value * 256.0 + b as f64;
                if b != 0xff {
                    all_ones = false;
                }
            }
            None => {
                value = f64::NAN;
                all_ones = false;
            }
        }
    }
    Ok(Vint {
        value,
        len: len as f64,
        unknown: !keep_marker && all_ones,
    })
}

struct El {
    id: f64,
    start: f64,
    end: f64,
}

/// `elements(buf, start, end)`: perezoso, como el generador (un error sale cuando se llega a él).
struct Elements<'a> {
    buf: &'a [u8],
    pos: f64,
    end: f64,
}

impl Iterator for Elements<'_> {
    type Item = Result<El, String>;
    fn next(&mut self) -> Option<Self::Item> {
        // `while (pos < end)` (con NaN, falso).
        if self.pos.partial_cmp(&self.end) != Some(std::cmp::Ordering::Less) {
            return None;
        }
        let id = match read_vint(self.buf, self.pos, true) {
            Ok(v) => v,
            Err(e) => {
                self.pos = f64::NAN;
                return Some(Err(e));
            }
        };
        self.pos += id.len;
        let size = match read_vint(self.buf, self.pos, false) {
            Ok(v) => v,
            Err(e) => {
                self.pos = f64::NAN;
                return Some(Err(e));
            }
        };
        self.pos += size.len;
        let data_end = if size.unknown {
            self.end
        } else {
            js_min(self.end, self.pos + size.value)
        };
        let el = El {
            id: id.value,
            start: self.pos,
            end: data_end,
        };
        self.pos = data_end;
        Some(Ok(el))
    }
}

fn elements(buf: &[u8], start: f64, end: f64) -> Elements<'_> {
    Elements {
        buf,
        pos: start,
        end,
    }
}

/// `readUint(buf, s, e)`.
fn read_uint(buf: &[u8], s: f64, e: f64) -> f64 {
    let mut v = 0.0;
    let mut i = s;
    while i < e {
        v = v * 256.0 + at(buf, i).map(f64::from).unwrap_or(f64::NAN);
        i += 1.0;
    }
    v
}

pub struct Demuxed {
    pub opus_head: Vec<u8>,
    pub packets: Vec<Vec<u8>>,
    pub codec_delay: f64,
}

/// `demuxWebmOpus(buf)`.
pub fn demux_webm_opus(buf: &[u8]) -> Result<Demuxed, String> {
    let mut opus_head: Option<Vec<u8>> = None;
    let mut codec_delay = 0.0;
    let mut packets: Vec<Vec<u8>> = Vec::new();
    fn walk(
        buf: &[u8],
        start: f64,
        end: f64,
        head: &mut Option<Vec<u8>>,
        delay: &mut f64,
        packets: &mut Vec<Vec<u8>>,
    ) -> Result<(), String> {
        for el in elements(buf, start, end) {
            let el = el?;
            if el.id == ID_TRACK_ENTRY {
                let mut codec = String::new();
                let mut private: Option<Vec<u8>> = None;
                for c in elements(buf, el.start, el.end) {
                    let c = c?;
                    if c.id == ID_CODEC_ID {
                        codec = subarray(buf, c.start, c.end)
                            .iter()
                            .map(|b| char::from(*b))
                            .collect();
                    } else if c.id == ID_CODEC_PRIVATE {
                        private = Some(subarray(buf, c.start, c.end).to_vec());
                    } else if c.id == ID_CODEC_DELAY {
                        *delay = read_uint(buf, c.start, c.end);
                    }
                }
                if codec == "A_OPUS" {
                    if let Some(p) = private {
                        *head = Some(p);
                    }
                }
            } else if el.id == ID_SIMPLE_BLOCK || el.id == ID_BLOCK {
                read_block(buf, el.start, el.end, packets)?;
            } else if is_master(el.id) {
                walk(buf, el.start, el.end, head, delay, packets)?;
            }
        }
        Ok(())
    }
    walk(
        buf,
        0.0,
        buf.len() as f64,
        &mut opus_head,
        &mut codec_delay,
        &mut packets,
    )?;
    let opus_head = opus_head.ok_or("No hay pista Opus en el WebM")?;
    Ok(Demuxed {
        opus_head,
        packets,
        codec_delay,
    })
}

/// `readBlock(buf, start, end, out)`.
fn read_block(buf: &[u8], start: f64, end: f64, out: &mut Vec<Vec<u8>>) -> Result<(), String> {
    let mut pos = start;
    let track = read_vint(buf, pos, false)?;
    pos += track.len;
    pos += 2.0;
    let flags = at(buf, pos);
    pos += 1.0;
    // `(undefined >> 1) & 3` es 0.
    let lacing = flags.map(|f| (f >> 1) & 3).unwrap_or(0);
    if lacing == 0 {
        out.push(subarray(buf, pos, end).to_vec());
        return Ok(());
    }
    let count = at(buf, pos).map(|c| c as f64 + 1.0).unwrap_or(f64::NAN);
    pos += 1.0;
    let mut sizes: Vec<f64> = Vec::new();
    // `for (let i = 0; i < count - 1; i++)`: con NaN no da vueltas.
    let loops = |n: f64| {
        if n.is_nan() {
            0
        } else {
            n.max(0.0).ceil() as usize
        }
    };
    if lacing == 1 {
        for _ in 0..loops(count - 1.0) {
            let mut s = 0.0;
            loop {
                let b = at(buf, pos);
                pos += 1.0;
                s += b.map(f64::from).unwrap_or(f64::NAN);
                if b != Some(255) {
                    break;
                }
            }
            sizes.push(s);
        }
    } else if lacing == 3 {
        let mut v = read_vint(buf, pos, false)?;
        pos += v.len;
        sizes.push(v.value);
        let mut i = 1usize;
        while (i as f64) < count - 1.0 {
            v = read_vint(buf, pos, false)?;
            pos += v.len;
            let bias = 2f64.powf(7.0 * v.len - 1.0) - 1.0;
            sizes.push(sizes[i - 1] + (v.value - bias));
            i += 1;
        }
    } else {
        let each = (end - pos) / count;
        for _ in 0..loops(count - 1.0) {
            sizes.push(each);
        }
    }
    let used: f64 = sizes.iter().sum();
    sizes.push(end - pos - used);
    for s in sizes {
        out.push(subarray(buf, pos, pos + s).to_vec());
        pos += s;
    }
    Ok(())
}

/// `opusSamples(packet)` (RFC 6716 §3.1).
pub fn opus_samples(packet: &[u8]) -> u64 {
    let Some(&toc) = packet.first() else { return 0 };
    let config = toc >> 3;
    let frame: u64 = if config < 12 {
        [480, 960, 1920, 2880][(config & 3) as usize]
    } else if config < 16 {
        [480, 960][(config & 1) as usize]
    } else {
        [120, 240, 480, 960][(config & 3) as usize]
    };
    let frames: u64 = match toc & 3 {
        0 => 1,
        3 => packet.get(1).map(|b| (b & 0x3f) as u64).unwrap_or(0),
        _ => 2,
    };
    frame * frames
}

// ------------------------------------------------------------------ Ogg

fn crc_table() -> &'static [u32; 256] {
    static T: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, slot) in t.iter_mut().enumerate() {
            let mut r = (i as u32) << 24;
            for _ in 0..8 {
                r = if r & 0x8000_0000 != 0 {
                    (r << 1) ^ 0x04c1_1db7
                } else {
                    r << 1
                };
            }
            *slot = r;
        }
        t
    })
}

fn crc(buf: &[u8]) -> u32 {
    let t = crc_table();
    buf.iter().fold(0u32, |c, b| {
        (c << 8) ^ t[(((c >> 24) ^ *b as u32) & 0xff) as usize]
    })
}

struct OggWriter {
    serial: u32,
    seq: u32,
    out: Vec<u8>,
}

impl OggWriter {
    fn page(&mut self, segments: &[u8], payload: &[u8], granule: i64, flags: u8) {
        let mut h = Vec::with_capacity(27 + segments.len() + payload.len());
        h.extend_from_slice(b"OggS");
        h.push(0);
        h.push(flags);
        h.extend_from_slice(&granule.to_le_bytes());
        h.extend_from_slice(&self.serial.to_le_bytes());
        h.extend_from_slice(&self.seq.to_le_bytes());
        self.seq = self.seq.wrapping_add(1);
        h.extend_from_slice(&0u32.to_le_bytes());
        h.push(segments.len() as u8);
        h.extend_from_slice(segments);
        h.extend_from_slice(payload);
        let c = crc(&h);
        h[22..26].copy_from_slice(&c.to_le_bytes());
        self.out.extend(h);
    }

    /// `packets(list, granules, { bos, eos })`.
    fn packets(&mut self, list: &[&[u8]], granules: &[i64], bos: bool, eos: bool) {
        let mut p = Pending {
            last_granule: -1,
            first: true,
            ..Pending::default()
        };
        let mut last_seen: i64 = 0;
        for (idx, pkt) in list.iter().enumerate() {
            let mut lac: Vec<usize> = Vec::new();
            let mut n = pkt.len();
            while n >= 255 {
                lac.push(255);
                n -= 255;
            }
            lac.push(n);
            let mut off = 0usize;
            for (i, l) in lac.iter().enumerate() {
                p.segs.push(*l as u8);
                p.parts.extend_from_slice(&pkt[off..off + l]);
                off += l;
                p.size += l;
                let done = i == lac.len() - 1;
                if done {
                    p.last_granule = granules[idx];
                    last_seen = p.last_granule;
                }
                if p.segs.len() == 255 {
                    p.cont_next = !done;
                    p.emit(self, false, bos, eos);
                }
            }
            if p.size > 4000 && idx < list.len() - 1 && !p.segs.is_empty() {
                p.cont_next = false;
                p.emit(self, false, bos, eos);
            }
        }
        p.cont_next = false;
        if !p.segs.is_empty() {
            p.emit(self, true, bos, eos);
        } else if eos {
            p.last_granule = last_seen;
            p.emit(self, true, bos, eos);
        }
    }
}

/// Las variables de `packets()` que `emit` reinicia.
#[derive(Default)]
struct Pending {
    segs: Vec<u8>,
    parts: Vec<u8>,
    size: usize,
    last_granule: i64,
    cont_this: bool,
    cont_next: bool,
    first: bool,
}

impl Pending {
    /// `emit(isLast)`.
    fn emit(&mut self, w: &mut OggWriter, is_last: bool, bos: bool, eos: bool) {
        let flags = u8::from(self.cont_this)
            | (if bos && self.first { 2 } else { 0 })
            | (if eos && is_last { 4 } else { 0 });
        w.page(&self.segs, &self.parts, self.last_granule, flags);
        self.first = false;
        self.segs.clear();
        self.parts.clear();
        self.size = 0;
        self.last_granule = -1;
        self.cont_this = self.cont_next;
    }
}

/// `String(v)` de los valores de las etiquetas (JSON).
fn tag_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        v => crate::js::to_display(v),
    }
}

/// `opusTags(tags, picture)`: `tags` en orden, como `Object.entries`.
pub fn opus_tags(tags: &[(String, Value)], picture: Option<(&str, &[u8])>) -> Vec<u8> {
    let vendor = b"BitChord Desktop";
    let mut comments: Vec<Vec<u8>> = Vec::new();
    for (k, v) in tags {
        if v.is_null() || v.as_str() == Some("") {
            continue;
        }
        let vals: Vec<&Value> = match v {
            Value::Array(a) => a.iter().collect(),
            v => vec![v],
        };
        for val in vals {
            comments.push(format!("{k}={}", tag_text(val)).into_bytes());
        }
    }
    if let Some((mime, data)) = picture {
        let mut c = b"METADATA_BLOCK_PICTURE=".to_vec();
        c.extend(STANDARD.encode(flac_picture(mime, data)).into_bytes());
        comments.push(c);
    }
    let mut out = b"OpusTags".to_vec();
    out.extend((vendor.len() as u32).to_le_bytes());
    out.extend_from_slice(vendor);
    out.extend((comments.len() as u32).to_le_bytes());
    for c in comments {
        out.extend((c.len() as u32).to_le_bytes());
        out.extend(c);
    }
    out
}

/// `flacPicture({ mime, data })` (ancho y alto 0).
pub fn flac_picture(mime: &str, data: &[u8]) -> Vec<u8> {
    let be = |n: u32| n.to_be_bytes();
    let mut out = Vec::new();
    out.extend(be(3));
    out.extend(be(mime.len() as u32));
    out.extend_from_slice(mime.as_bytes());
    out.extend(be(5));
    out.extend_from_slice(b"Cover");
    out.extend(be(0));
    out.extend(be(0));
    out.extend(be(24));
    out.extend(be(0));
    out.extend(be(data.len() as u32));
    out.extend_from_slice(data);
    out
}

/// `webmToOggOpus(webm, tags, picture)`. `serial`: el número de serie Ogg (en JS, al azar).
pub fn webm_to_ogg_opus(
    webm: &[u8],
    tags: &[(String, Value)],
    picture: Option<(&str, &[u8])>,
    serial: Option<u32>,
) -> Result<Vec<u8>, String> {
    let d = demux_webm_opus(webm)?;
    let serial = serial.unwrap_or_else(|| {
        use aes_gcm::aead::rand_core::RngCore as _;
        aes_gcm::aead::OsRng.next_u32()
    });
    let mut w = OggWriter {
        serial,
        seq: 0,
        out: Vec::new(),
    };
    w.packets(&[&d.opus_head], &[0], true, false);
    let t = opus_tags(tags, picture);
    w.packets(&[&t], &[0], false, false);
    let mut g = 0i64;
    let granules: Vec<i64> = d
        .packets
        .iter()
        .map(|p| {
            g += opus_samples(p) as i64;
            g
        })
        .collect();
    let list: Vec<&[u8]> = d.packets.iter().map(Vec::as_slice).collect();
    w.packets(&list, &granules, false, true);
    Ok(w.out)
}

// ------------------------------------------------------------------ MP4

struct Bx {
    kind: [u8; 4],
    start: usize,
    end: usize,
    header: usize,
}

fn u32_be(b: &[u8], p: usize) -> Result<u32, String> {
    b.get(p..p + 4)
        .map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]))
        .ok_or_else(|| out_of_range(p, b.len(), 4))
}

fn u64_be(b: &[u8], p: usize) -> Result<u64, String> {
    b.get(p..p + 8)
        .map(|x| u64::from_be_bytes([x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7]]))
        .ok_or_else(|| out_of_range(p, b.len(), 8))
}

/// El mensaje de Node al leer fuera del búfer.
fn out_of_range(p: usize, len: usize, n: usize) -> String {
    format!(
        "The value of \"offset\" is out of range. It must be >= 0 and <= {}. Received {p}",
        len.saturating_sub(n)
    )
}

/// `boxes(buf, start, end)`.
fn boxes(buf: &[u8], start: usize, end: usize) -> Result<Vec<Bx>, String> {
    let mut out = Vec::new();
    let mut pos = start;
    while pos + 8 <= end {
        let mut size = u32_be(buf, pos)? as u64;
        let mut kind = [0u8; 4];
        kind.copy_from_slice(&buf[pos + 4..pos + 8]);
        let mut header = 8u64;
        if size == 1 {
            size = u64_be(buf, pos + 8)?;
            header = 16;
        } else if size == 0 {
            size = (end - pos) as u64;
        }
        if size < header || pos as u64 + size > end as u64 {
            break;
        }
        out.push(Bx {
            kind,
            start: pos,
            end: pos + size as usize,
            header: header as usize,
        });
        pos += size as usize;
    }
    Ok(out)
}

fn mk_box(kind: &[u8], payload: &[&[u8]]) -> Vec<u8> {
    let len: usize = payload.iter().map(|p| p.len()).sum();
    let mut out = Vec::with_capacity(len + 8);
    out.extend(((len + 8) as u32).to_be_bytes());
    out.extend_from_slice(&kind[..4]);
    for p in payload {
        out.extend_from_slice(p);
    }
    out
}

fn full_box(kind: &[u8], version: u32, flags: u32, payload: &[&[u8]]) -> Vec<u8> {
    let vf = (((version & 0xff) << 24) | (flags & 0x00ff_ffff)).to_be_bytes();
    let mut all: Vec<&[u8]> = vec![&vf];
    all.extend_from_slice(payload);
    mk_box(kind, &all)
}

fn data_atom(type_code: u32, value: &[u8]) -> Vec<u8> {
    let mut h = type_code.to_be_bytes().to_vec();
    h.extend(0u32.to_be_bytes());
    mk_box(b"data", &[&h, value])
}

/// Las etiquetas de `tagMp4`, como en el objeto de JS.
#[derive(Default, Clone)]
pub struct Mp4Tags {
    pub fields: Vec<(String, Value)>,
}

impl Mp4Tags {
    fn get(&self, k: &str) -> &Value {
        self.fields
            .iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v)
            .unwrap_or(&Value::Null)
    }
}

fn build_ilst(tags: &Mp4Tags, cover: Option<(&str, &[u8])>) -> Result<Vec<u8>, String> {
    let map: [(&str, &[u8]); 9] = [
        ("title", b"\xa9nam"),
        ("artist", b"\xa9ART"),
        ("album", b"\xa9alb"),
        ("albumArtist", b"aART"),
        ("date", b"\xa9day"),
        ("genre", b"\xa9gen"),
        ("comment", b"\xa9cmt"),
        ("lyrics", b"\xa9lyr"),
        ("encoder", b"\xa9too"),
    ];
    let mut items: Vec<Vec<u8>> = Vec::new();
    for (k, atom) in map {
        let v = tags.get(k);
        if crate::js::truthy(v) {
            items.push(mk_box(atom, &[&data_atom(1, tag_text(v).as_bytes())]));
        }
    }
    let track = tags.get("track");
    if crate::js::truthy(track) {
        let u16v = |v: &Value| -> Result<u16, String> {
            let x = v.as_f64().unwrap_or(f64::NAN);
            if !(0.0..=65535.0).contains(&x) {
                return Err(format!("The value of \"value\" is out of range. It must be >= 0 and <= 65535. Received {}", crate::js::to_display(v)));
            }
            Ok(x as u16)
        };
        let mut b = vec![0u8; 8];
        b[2..4].copy_from_slice(&u16v(track)?.to_be_bytes());
        let total = tags.get("trackTotal");
        let t = if crate::js::truthy(total) {
            u16v(total)?
        } else {
            0
        };
        b[4..6].copy_from_slice(&t.to_be_bytes());
        items.push(mk_box(b"trkn", &[&data_atom(0, &b)]));
    }
    if let Some((mime, data)) = cover {
        if !data.is_empty() {
            items.push(mk_box(
                b"covr",
                &[&data_atom(if mime == "image/png" { 14 } else { 13 }, data)],
            ));
        }
    }
    let refs: Vec<&[u8]> = items.iter().map(Vec::as_slice).collect();
    Ok(mk_box(b"ilst", &refs))
}

fn build_meta(tags: &Mp4Tags, cover: Option<(&str, &[u8])>) -> Result<Vec<u8>, String> {
    let hdlr = full_box(b"hdlr", 0, 0, &[&[0; 4], b"mdir", b"appl", &[0; 8], &[0]]);
    let ilst = build_ilst(tags, cover)?;
    Ok(full_box(b"meta", 0, 0, &[&hdlr, &ilst]))
}

/// `shiftOffsets(buf, start, end, delta, from)`.
fn shift_offsets(
    buf: &mut [u8],
    start: usize,
    end: usize,
    delta: i64,
    from: u64,
) -> Result<(), String> {
    for b in boxes(buf, start, end)? {
        let inner = b.start + b.header;
        match &b.kind {
            b"trak" | b"mdia" | b"minf" | b"stbl" | b"moov" | b"mvex" | b"edts" => {
                shift_offsets(buf, inner, b.end, delta, from)?
            }
            b"stco" => {
                let n = u32_be(buf, inner + 4)?;
                for i in 0..n as usize {
                    let p = inner + 8 + i * 4;
                    let v = u32_be(buf, p)? as u64;
                    if v >= from {
                        let nv = v as i64 + delta;
                        if !(0..=u32::MAX as i64).contains(&nv) {
                            return Err(format!("The value of \"value\" is out of range. It must be >= 0 and <= 4294967295. Received {nv}"));
                        }
                        buf[p..p + 4].copy_from_slice(&(nv as u32).to_be_bytes());
                    }
                }
            }
            b"co64" => {
                let n = u32_be(buf, inner + 4)?;
                for i in 0..n as usize {
                    let p = inner + 8 + i * 8;
                    let v = u64_be(buf, p)?;
                    if v >= from {
                        buf[p..p + 8].copy_from_slice(&(v as i64 + delta).to_be_bytes());
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// `shiftFragments(buf, delta, from)`.
fn shift_fragments(buf: &mut [u8], delta: i64, from: u64) -> Result<(), String> {
    for top in boxes(buf, 0, buf.len())? {
        if &top.kind != b"moof" {
            continue;
        }
        for traf in boxes(buf, top.start + top.header, top.end)? {
            if &traf.kind != b"traf" {
                continue;
            }
            for b in boxes(buf, traf.start + traf.header, traf.end)? {
                if &b.kind != b"tfhd" {
                    continue;
                }
                let flags = u32_be(buf, b.start + b.header)? & 0x00ff_ffff;
                if flags & 1 != 0 {
                    let p = b.start + b.header + 8;
                    let v = u64_be(buf, p)?;
                    if v >= from {
                        buf[p..p + 8].copy_from_slice(&(v as i64 + delta).to_be_bytes());
                    }
                }
            }
        }
    }
    Ok(())
}

/// `tagMp4(input, tags, cover)`.
pub fn tag_mp4(
    input: &[u8],
    tags: &Mp4Tags,
    cover: Option<(&str, &[u8])>,
) -> Result<Vec<u8>, String> {
    let top = boxes(input, 0, input.len())?;
    let moov = top
        .iter()
        .find(|b| &b.kind == b"moov")
        .ok_or("MP4 sin moov")?;
    let children = boxes(input, moov.start + moov.header, moov.end)?;
    let udta = mk_box(b"udta", &[&build_meta(tags, cover)?]);
    let mut body: Vec<&[u8]> = children
        .iter()
        .filter(|c| &c.kind != b"udta")
        .map(|c| &input[c.start..c.end])
        .collect();
    body.push(&udta);
    let new_moov = mk_box(b"moov", &body);
    let delta = new_moov.len() as i64 - (moov.end - moov.start) as i64;
    let mut out = Vec::with_capacity(input.len() + new_moov.len());
    out.extend_from_slice(&input[..moov.start]);
    out.extend_from_slice(&new_moov);
    out.extend_from_slice(&input[moov.end..]);
    if delta != 0 {
        let nm = boxes(&out, 0, out.len())?
            .into_iter()
            .find(|b| &b.kind == b"moov")
            .ok_or("MP4 sin moov")?;
        shift_offsets(
            &mut out,
            nm.start + nm.header,
            nm.end,
            delta,
            moov.end as u64,
        )?;
        shift_fragments(&mut out, delta, moov.end as u64)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Con `BITCHORD_MUX_DIR` (de `fixtures/mux-cases.mjs`): cada caso, byte a byte con el JS.
    #[test]
    fn js_outputs() {
        let Some(dir) = std::env::var_os("BITCHORD_MUX_DIR").map(std::path::PathBuf::from) else {
            return;
        };
        let cases: Vec<Value> = serde_json::from_str(
            &std::fs::read_to_string(dir.join("cases.json")).unwrap_or_default(),
        )
        .unwrap_or_default();
        let serial = (0.123456789f64 * 0xffff_ffffu32 as f64) as u32;
        let mut bad = Vec::new();
        for c in &cases {
            let id = c["id"].as_str().unwrap_or_default();
            let got: Result<Vec<u8>, String> = match c["kind"].as_str() {
                Some("webm") => {
                    let input = std::fs::read(dir.join(format!("{id}.in"))).unwrap_or_default();
                    let tags: Vec<(String, Value)> = c["tags"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|p| (p[0].as_str().unwrap_or_default().to_owned(), p[1].clone()))
                        .collect();
                    let pic = if c["cover"] == json!(true) {
                        Some(cover_bytes())
                    } else {
                        None
                    };
                    webm_to_ogg_opus(
                        &input,
                        &tags,
                        pic.as_ref().map(|d| ("image/jpeg", d.as_slice())),
                        Some(serial),
                    )
                }
                Some("mp4") => {
                    let input = std::fs::read(dir.join(format!("{id}.in"))).unwrap_or_default();
                    let tags = Mp4Tags {
                        fields: c["tags"]
                            .as_object()
                            .into_iter()
                            .flatten()
                            .map(|(k, v)| (k.clone(), v.clone()))
                            .collect(),
                    };
                    let cov = std::fs::read(dir.join(format!("{id}.cover"))).ok();
                    let mime = c["cover"].as_str().unwrap_or_default().to_owned();
                    tag_mp4(
                        &input,
                        &tags,
                        cov.as_ref().map(|d| (mime.as_str(), d.as_slice())),
                    )
                }
                Some("demux") => {
                    let input = std::fs::read(dir.join(c["input"].as_str().unwrap_or_default()))
                        .unwrap_or_default();
                    match demux_webm_opus(&input) {
                        Ok(d) => {
                            let ok = c["packets"]
                                == json!(d.packets.iter().map(Vec::len).collect::<Vec<_>>())
                                && c["codecDelay"].as_f64() == Some(d.codec_delay)
                                && c["head"].as_str() == Some(&STANDARD.encode(&d.opus_head));
                            if !ok {
                                bad.push(format!("{id}: paquetes/retardo/cabecera distintos"));
                            }
                        }
                        Err(e) => {
                            if c["error"].as_str() != Some(&e) {
                                bad.push(format!("{id}: error {e:?}, JS {:?}", c["error"]));
                            }
                        }
                    }
                    continue;
                }
                _ => continue,
            };
            match (
                got,
                c.get("ok").and_then(Value::as_str),
                c.get("error").and_then(Value::as_str),
            ) {
                (Ok(b), Some(want), _) => {
                    if STANDARD.encode(&b) != want {
                        bad.push(format!(
                            "{id}: bytes distintos ({} en Rust, {} en JS)",
                            b.len(),
                            STANDARD.decode(want).map(|w| w.len()).unwrap_or(0)
                        ));
                    }
                }
                (Err(e), _, Some(want)) => {
                    if e != want {
                        bad.push(format!("{id}: error {e:?}, JS {want:?}"));
                    }
                }
                (Ok(_), None, Some(want)) => {
                    bad.push(format!("{id}: Rust da bytes, JS error {want:?}"))
                }
                (Err(e), Some(_), _) => bad.push(format!("{id}: Rust error {e:?}, JS bytes")),
                _ => bad.push(format!("{id}: caso sin resultado")),
            }
        }
        assert!(
            bad.is_empty(),
            "{} de {} casos distintos:\n{}",
            bad.len(),
            cases.len(),
            bad.join("\n")
        );
        assert!(cases.len() > 60);
    }

    /// La carátula de los casos WebM: los bytes de `rnd(3000)` tras generar todos los WebM.
    fn cover_bytes() -> Vec<u8> {
        std::env::var_os("BITCHORD_MUX_DIR")
            .map(std::path::PathBuf::from)
            .and_then(|d| std::fs::read(d.join("webm-cover.bin")).ok())
            .unwrap_or_default()
    }
}
