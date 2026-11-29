//! Formatos que no son FLAC ni WAV, con `lofty` y el vocabulario de music-metadata traducido
//! por tabla (ADR-027: etiquetas iguales, datos técnicos con margen). WMA y WebM no los lee lofty:
//! salen sin etiquetas ni datos técnicos (queda en `MAP.md`).

use std::io::Cursor;
use std::path::Path;

use lofty::file::{AudioFile, FileType, TaggedFileExt};
use lofty::prelude::{Accessor, ItemKey};

use super::collector::{Collector, Picture, Value, NATIVE};
use super::{Format, Metadata, Options};

/// Contenedor y códec con los nombres de music-metadata.
fn names(t: FileType) -> (&'static str, &'static str, bool) {
    match t {
        FileType::Mpeg => ("MPEG", "MPEG 1 Layer 3", false),
        FileType::Mp4 => ("M4A/mp42/isom", "MPEG-4/AAC", false),
        FileType::Aac => ("ADTS", "AAC", false),
        FileType::Opus => ("Ogg", "Opus", false),
        FileType::Vorbis => ("Ogg", "Vorbis I", false),
        FileType::Speex => ("Ogg", "Speex", false),
        FileType::Ape => ("Monkey's Audio", "APE", true),
        FileType::WavPack => ("WavPack", "PCM", true),
        FileType::Aiff => ("AIFF", "PCM", true),
        _ => ("", "", false),
    }
}

pub fn parse(_path: &Path, data: &[u8], opts: Options) -> Result<Metadata, String> {
    let probe = lofty::probe::Probe::new(Cursor::new(data));
    let Ok(probe) = probe.guess_file_type() else {
        return Ok(Metadata::default());
    };
    let Ok(file) = probe.read() else {
        return Ok(Metadata::default());
    };
    let props = file.properties();
    let (container, codec, lossless) = names(file.file_type());
    let mut format = Format {
        container: (!container.is_empty()).then(|| container.to_owned()),
        codec: (!codec.is_empty()).then(|| codec.to_owned()),
        lossless: Some(lossless),
        sample_rate: props.sample_rate().map(f64::from),
        bits_per_sample: props.bit_depth().map(f64::from),
        channels: props.channels().map(f64::from),
        ..Format::default()
    };
    let secs = props.duration().as_secs_f64();
    if secs > 0.0 {
        format.duration = Some(secs);
    }
    if let Some(kbps) = props.audio_bitrate().or(props.overall_bitrate()) {
        format.bitrate = Some(kbps as f64 * 1000.0);
    }

    let mut col = Collector::default();
    if let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) {
        if let Some(t) = tag.title() {
            col.add(NATIVE, "title", Value::Text(t.into_owned()));
        }
        for a in tag.get_strings(&ItemKey::TrackArtist) {
            col.add(NATIVE, "artist", Value::Text(a.to_owned()));
        }
        if let Some(a) = tag.album() {
            col.add(NATIVE, "album", Value::Text(a.into_owned()));
        }
        if let Some(n) = tag.track() {
            let v = match tag.track_total() {
                Some(t) => format!("{n}/{t}"),
                None => n.to_string(),
            };
            col.add(NATIVE, "track", Value::Text(v));
        }
        if let Some(n) = tag.disk() {
            col.add(NATIVE, "disk", Value::Text(n.to_string()));
        }
        if let Some(y) = tag.year() {
            col.add(NATIVE, "year", Value::Text(y.to_string()));
        }
        for g in tag.get_strings(&ItemKey::Genre) {
            col.add(NATIVE, "genre", Value::Text(g.to_owned()));
        }
        for (key, id) in [
            (ItemKey::ReplayGainTrackGain, "replaygain_track_gain"),
            (ItemKey::ReplayGainTrackPeak, "replaygain_track_peak"),
            (ItemKey::ReplayGainAlbumGain, "replaygain_album_gain"),
        ] {
            if let Some(v) = tag.get_string(&key) {
                col.add(NATIVE, id, Value::Text(v.to_owned()));
            }
        }
        if !opts.skip_covers {
            for p in tag.pictures() {
                let format = p
                    .mime_type()
                    .map(|m| m.as_str().to_owned())
                    .unwrap_or_default();
                col.add(
                    NATIVE,
                    "picture",
                    Value::Picture(Picture {
                        format,
                        data: p.data().to_vec(),
                    }),
                );
            }
        }
    }
    Ok(Metadata {
        format,
        common: col.common,
    })
}
