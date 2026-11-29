//! `FlacParser` de music-metadata (con `VorbisTagMapper` y `VorbisPictureToken`).

use super::collector::{Collector, Picture, Value, NATIVE};
use super::{utf8, Eof, Format, Metadata, Options, Reader};

/// `VorbisTagMapper`: las claves que llegan a los campos que usa src/local.js.
pub(crate) fn vorbis_tag(key: &str) -> Option<&'static str> {
    Some(match key {
        "TITLE" => "title",
        "ARTIST" => "artist",
        "ARTISTS" | "DISCOGS_ARTISTS" | "DISCOGS_ARTIST_NAME" => "artists",
        "ALBUM" => "album",
        "DATE" | "DISCOGS_RELEASED" => "date",
        "TRACKNUMBER" => "track",
        "DISCNUMBER" => "disk",
        "TRACKTOTAL" => "totaltracks",
        "GENRE" | "STYLE" => "genre",
        "METADATA_BLOCK_PICTURE" => "picture",
        "REPLAYGAIN_TRACK_GAIN" => "replaygain_track_gain",
        "REPLAYGAIN_TRACK_PEAK" => "replaygain_track_peak",
        "REPLAYGAIN_ALBUM_GAIN" => "replaygain_album_gain",
        _ => return None,
    })
}

/// `VorbisPictureToken.get`.
pub(crate) fn picture_block(b: &[u8]) -> Result<Picture, Eof> {
    let mut r = Reader::new(b);
    let _type = r.u32_be()?;
    let mime_len = r.u32_be()? as usize;
    let format = utf8(r.take(mime_len)?);
    let desc_len = r.u32_be()? as usize;
    r.skip(desc_len)?;
    r.skip(16)?; // ancho, alto, profundidad, colores indexados
    let len = r.u32_be()? as usize;
    // `buffer.slice` no lanza si se queda corto: da lo que haya.
    let start = r.pos.min(b.len());
    let end = start.saturating_add(len).min(b.len());
    Ok(Picture {
        format,
        data: b[start..end].to_vec(),
    })
}

/// VORBIS_COMMENT: proveedor y comentarios `CLAVE=valor`.
pub(crate) fn vorbis_comment(
    data: &[u8],
    col: &mut Collector,
    format: &mut Format,
    opts: Options,
) -> Result<(), String> {
    let mut r = Reader::new(data);
    let eof = |_| "End-Of-Stream".to_string();
    let vlen = r.u32_le().map_err(eof)? as usize;
    let vendor = utf8(r.take(vlen).map_err(eof)?);
    if !vendor.is_empty() {
        format.tool = Some(vendor);
    }
    let n = r.u32_le().map_err(eof)? as i32;
    if n < 0 {
        return Err("Invalid array length".into());
    }
    for _ in 0..n {
        let len = r.u32_le().map_err(eof)? as usize;
        let v = utf8(r.take(len).map_err(eof)?);
        let (key, value) = match v.find('=') {
            Some(i) => (v[..i].to_uppercase(), v[i + 1..].to_owned()),
            None => (String::new(), v.clone()),
        };
        if key == "ENCODER" {
            format.tool = Some(value.clone());
        }
        let Some(id) = vorbis_tag(&key) else { continue };
        if id == "picture" {
            if opts.skip_covers {
                continue;
            }
            use base64::Engine as _;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(value.trim())
                .unwrap_or_default();
            if let Ok(p) = picture_block(&bytes) {
                col.add(NATIVE, id, Value::Picture(p));
            }
        } else {
            col.add(NATIVE, id, Value::Text(value));
        }
    }
    Ok(())
}

/// Un ID3v2 delante (`AbstractID3Parser`): se salta su tamaño.
fn skip_id3v2(r: &mut Reader<'_>) {
    let d = &r.data[r.pos..];
    if d.len() >= 10 && &d[..3] == b"ID3" {
        let size = d[6..10]
            .iter()
            .fold(0usize, |a, b| (a << 7) | (*b as usize & 0x7f));
        let footer = if d[5] & 0x10 != 0 { 10 } else { 0 };
        r.pos += 10 + size + footer;
    }
}

pub fn parse(data: &[u8], opts: Options) -> Result<Metadata, String> {
    let mut r = Reader::new(data);
    skip_id3v2(&mut r);
    let mut format = Format::default();
    let mut col = Collector::default();
    match r.take(4) {
        Ok(b"fLaC") => {}
        Ok(_) => return Err("FLAC: Invalid FLAC preamble".into()),
        Err(Eof) => return Ok(Metadata::default()),
    }
    // Hasta el bloque marcado como último; un archivo cortado deja lo leído (EndOfStreamError).
    let cut = loop {
        let Ok(head) = r.take(4) else { break true };
        let last = head[0] & 0x80 != 0;
        let kind = head[0] & 0x7f;
        let len = u32::from_be_bytes([0, head[1], head[2], head[3]]) as usize;
        match kind {
            0 => {
                if len != 34 {
                    return Err("FLAC: Unexpected block-stream-info length".into());
                }
                let Ok(b) = r.take(34) else { break true };
                format.container = Some("FLAC".into());
                let sample_rate =
                    ((b[10] as u32) << 12) | ((b[11] as u32) << 4) | ((b[12] as u32) >> 4);
                let channels = ((b[12] >> 1) & 0x07) + 1;
                let bps = (((b[12] & 0x01) << 4) | (b[13] >> 4)) + 1;
                let total = (((b[13] & 0x0f) as u64) << 32)
                    | u32::from_be_bytes([b[14], b[15], b[16], b[17]]) as u64;
                format.codec = Some("FLAC".into());
                format.lossless = Some(true);
                format.channels = Some(channels as f64);
                format.bits_per_sample = Some(bps as f64);
                format.sample_rate = Some(sample_rate as f64);
                if total > 0 {
                    format.duration = Some(total as f64 / sample_rate as f64);
                }
            }
            4 => {
                let Ok(b) = r.take(len) else { break true };
                vorbis_comment(b, &mut col, &mut format, opts)?;
            }
            6 => {
                if opts.skip_covers {
                    if r.skip(len).is_err() {
                        break true;
                    }
                } else {
                    let Ok(b) = r.take(len) else { break true };
                    if let Ok(p) = picture_block(b) {
                        col.add(NATIVE, "picture", Value::Picture(p));
                    }
                }
            }
            _ => {
                if r.skip(len).is_err() {
                    break true;
                }
            }
        }
        if last {
            break false;
        }
    };
    if !cut {
        if let Some(d) = format.duration.filter(|d| *d != 0.0) {
            let data_size = data.len().saturating_sub(r.pos);
            format.bitrate = Some(8.0 * data_size as f64 / d);
        }
    }
    Ok(Metadata {
        format,
        common: col.common,
    })
}
