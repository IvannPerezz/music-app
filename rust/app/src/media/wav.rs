//! `WaveParser` de music-metadata (RIFF/WAVE con LIST/INFO).

use super::collector::{Collector, Value, NATIVE};
use super::{latin1, utf8, Format, Metadata, Options, Reader};

/// `riffInfoTagMap`, solo lo que llega a los campos que usa src/local.js.
fn info_tag(id: &str) -> Option<&'static str> {
    Some(match id {
        "IART" => "artist",
        "ICRD" => "date",
        "INAM" | "TITL" => "title",
        "IPRD" | "IRPD" => "album",
        "ITRK" | "IPRT" => "track",
        "GNRE" | "IGNR" => "genre",
        "YEAR" => "year",
        _ => return None,
    })
}

fn format_name(tag: u16) -> String {
    match tag {
        0x0001 => "PCM".into(),
        0x0002 => "ADPCM".into(),
        0x0003 => "IEEE_FLOAT".into(),
        0x0006 => "ALAW".into(),
        0x0007 => "MULAW".into(),
        0x0011 => "DVI_ADPCM".into(),
        0x0031 => "GSM610".into(),
        n => format!("non-PCM ({n})"),
    }
}

pub fn parse(data: &[u8], _opts: Options) -> Result<Metadata, String> {
    let mut r = Reader::new(data);
    let mut format = Format::default();
    let mut col = Collector::default();
    let Ok(id) = r.take(4) else {
        return Ok(Metadata::default());
    };
    let Ok(riff_size) = r.u32_le() else {
        return Ok(Metadata::default());
    };
    if id != b"RIFF" {
        return Ok(Metadata::default());
    }
    let mut code_page: Option<u16> = None;
    let mut pending: Vec<(String, Vec<u8>)> = Vec::new();
    let mut block_align = 0u32;
    let mut avg_bytes = 0u32;
    let mut fact_samples: Option<u32> = None;

    // parseRiffChunk; un EndOfStreamError corta y se queda con lo leído.
    (|| -> Result<(), String> {
        let eof = |_| "eof".to_string();
        let kind = latin1(r.take(4).map_err(eof)?);
        format.container = Some(kind.clone());
        if kind != "WAVE" {
            return Err(format!("Unsupported RIFF format: RIFF/{kind}"));
        }
        let mut remaining = riff_size as i64 - 4;
        while remaining >= 8 {
            let cid = latin1(r.take(4).map_err(eof)?);
            let size = r.u32_le().map_err(eof)?;
            remaining -= 8 + size as i64;
            match cid.as_str() {
                "CSET" => {
                    let b = r.take(size as usize).map_err(eof)?;
                    code_page = b.get(0..2).map(|x| u16::from_le_bytes([x[0], x[1]]));
                }
                "LIST" => {
                    let list_type = latin1(r.take(4).map_err(eof)?);
                    if list_type == "INFO" {
                        let mut left = size as i64 - 4;
                        while left >= 8 {
                            let tid = latin1(r.take(4).map_err(eof)?);
                            let tsize = r.u32_le().map_err(eof)? as usize;
                            let len = tsize + (tsize & 1);
                            let bytes = r.take(len).map_err(eof)?;
                            pending.push((tid, bytes[..tsize.min(bytes.len())].to_vec()));
                            left -= 8 + len as i64;
                        }
                        if left != 0 {
                            return Err(format!("Illegal remaining size: {left}"));
                        }
                    } else {
                        r.skip((size as usize).saturating_sub(4)).map_err(eof)?;
                    }
                }
                "fact" => {
                    format.lossless = Some(false);
                    let b = r.take(size as usize).map_err(eof)?;
                    fact_samples = b
                        .get(0..4)
                        .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]));
                }
                "fmt " => {
                    let b = r.take(size as usize).map_err(eof)?;
                    let mut f = Reader::new(b);
                    let tag = f.u16_le().map_err(eof)?;
                    let ch = f.u16_le().map_err(eof)?;
                    let rate = f.u32_le().map_err(eof)?;
                    avg_bytes = f.u32_le().map_err(eof)?;
                    block_align = f.u16_le().map_err(eof)? as u32;
                    let bits = f.u16_le().map_err(eof)?;
                    format.codec = Some(format_name(tag));
                    format.bits_per_sample = Some(bits as f64);
                    format.sample_rate = Some(rate as f64);
                    format.channels = Some(ch as f64);
                }
                "data" => {
                    if format.lossless != Some(false) {
                        format.lossless = Some(true);
                    }
                    let mut chunk = size as u64;
                    let calc = (data.len() - r.pos) as u64;
                    if calc < chunk {
                        chunk = calc;
                    }
                    let samples = match fact_samples {
                        Some(s) => Some(s as f64),
                        None if size == u32::MAX => None,
                        None => Some(chunk as f64 / block_align as f64),
                    };
                    if let Some(n) = samples.filter(|n| *n != 0.0 && !n.is_nan()) {
                        format.number_of_samples = Some(n);
                        if let Some(sr) = format.sample_rate.filter(|s| *s != 0.0) {
                            format.duration = Some(n / sr);
                        }
                    }
                    if avg_bytes > 0 {
                        format.bitrate = Some(avg_bytes as f64 * 8.0);
                    } else if let Some(d) = format.duration.filter(|d| *d != 0.0) {
                        format.bitrate = Some(chunk as f64 * 8.0 / d);
                    }
                    r.skip(size as usize).map_err(eof)?;
                }
                _ => r.skip(size as usize).map_err(eof)?,
            }
            if size % 2 == 1 {
                r.skip(1).map_err(eof)?;
            }
        }
        Ok(())
    })()
    .or_else(|e| if e == "eof" { Ok(()) } else { Err(e) })?;

    // flushInfoTags: con la página de códigos del CSET (Latin-1 si no hay).
    let decode: Option<fn(&[u8]) -> String> = match code_page {
        None | Some(0) | Some(28591) => Some(latin1),
        Some(1252) => Some(windows_1252),
        Some(65001) => Some(utf8),
        _ => None,
    };
    if let Some(decode) = decode {
        for (tid, bytes) in pending {
            let s = decode(&bytes);
            let v = s.split('\0').next().unwrap_or_default().to_owned();
            if let Some(id) = info_tag(&tid) {
                col.add(NATIVE, id, Value::Text(v));
            }
        }
    }
    Ok(Metadata {
        format,
        common: col.common,
    })
}

/// windows-1252 como lo decodifica `TextDecoder` (0x80–0x9F con su tabla).
fn windows_1252(bytes: &[u8]) -> String {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    bytes
        .iter()
        .map(|b| {
            if (0x80..0xa0).contains(b) {
                HIGH[(*b - 0x80) as usize]
            } else {
                char::from(*b)
            }
        })
        .collect()
}
