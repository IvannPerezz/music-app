//! Lectura de etiquetas y formato de archivos de audio, con los resultados de music-metadata 11
//! (lo que usa `src/local.js`). FLAC y WAV se leen con las mismas reglas que music-metadata
//! (`flac.rs`, `wav.rs`, `collector.rs`); el resto con `lofty`, con el margen de ADR-027.

mod collector;
mod flac;
mod other;
mod wav;

use std::path::Path;

pub use collector::{Common, Picture, Ratio, TrackNo};

/// `IAudioMetadata.format`, solo los campos que usa `src/local.js`. `None` = `undefined`.
#[derive(Debug, Default, Clone)]
pub struct Format {
    pub container: Option<String>,
    pub codec: Option<String>,
    pub codec_profile: Option<String>,
    pub tool: Option<String>,
    pub lossless: Option<bool>,
    pub sample_rate: Option<f64>,
    pub bits_per_sample: Option<f64>,
    pub channels: Option<f64>,
    pub duration: Option<f64>,
    pub bitrate: Option<f64>,
    pub number_of_samples: Option<f64>,
}

#[derive(Debug, Default, Clone)]
pub struct Metadata {
    pub format: Format,
    pub common: Common,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    pub skip_covers: bool,
}

/// `parseFile(path, options)`. `Err` donde music-metadata lanza (archivo que no es del formato
/// que dice su extensión, por ejemplo); un archivo cortado da lo que se pudo leer.
pub fn parse_file(path: &Path, opts: Options) -> Result<Metadata, String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "flac" => flac::parse(&data, opts),
        "wav" => wav::parse(&data, opts),
        _ => other::parse(path, &data, opts),
    }
}

/// Lector de bytes que se queda sin datos como el tokenizer de strtok3 (`EndOfStreamError`).
pub(crate) struct Reader<'a> {
    pub data: &'a [u8],
    pub pos: usize,
}

pub(crate) struct Eof;

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    pub fn take(&mut self, n: usize) -> Result<&'a [u8], Eof> {
        let end = self.pos.checked_add(n).ok_or(Eof)?;
        let s = self.data.get(self.pos..end).ok_or(Eof)?;
        self.pos = end;
        Ok(s)
    }
    pub fn skip(&mut self, n: usize) -> Result<(), Eof> {
        self.take(n).map(|_| ())
    }
    pub fn u32_le(&mut self) -> Result<u32, Eof> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    pub fn u32_be(&mut self) -> Result<u32, Eof> {
        let b = self.take(4)?;
        Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }
    pub fn u16_le(&mut self) -> Result<u16, Eof> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
}

/// `new TextDecoder('utf-8').decode(bytes)`: secuencias no válidas como U+FFFD y sin BOM inicial.
pub(crate) fn utf8(bytes: &[u8]) -> String {
    let s = String::from_utf8_lossy(bytes);
    s.strip_prefix('\u{feff}')
        .map(str::to_owned)
        .unwrap_or_else(|| s.into_owned())
}

/// `utf8` para el resto de módulos (cuerpos de `fetch`: `r.text()`).
pub fn utf8_pub(bytes: &[u8]) -> String {
    utf8(bytes)
}

/// Latin-1: cada byte es el carácter con ese código.
pub(crate) fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|b| char::from(*b)).collect()
}
