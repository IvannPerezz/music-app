//! `MetadataCollector` de music-metadata: cómo las etiquetas nativas (Vorbis, RIFF INFO) pasan
//! a `common`, con sus prioridades, valores únicos y el relleno de `artist`/`artists`.

use crate::js;

/// Prioridad del tipo de etiqueta nativo (el primero registrado por el parser).
pub const NATIVE: u32 = 1;
/// `originPriority.artificial`.
pub const ARTIFICIAL: u32 = 500;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrackNo {
    pub no: Option<f64>,
    pub of: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct Ratio {
    pub db: f64,
    pub ratio: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub format: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, Default)]
pub struct Common {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub artists: Vec<String>,
    pub album: Option<String>,
    /// `NaN` cuenta como «hay valor» en JS pero es falso para `c.year || null`.
    pub year: Option<f64>,
    pub genre: Vec<String>,
    pub track: TrackNo,
    pub disk: TrackNo,
    pub picture: Vec<Picture>,
    pub replaygain_track_gain: Option<Ratio>,
    pub replaygain_track_peak: Option<Ratio>,
    pub replaygain_album_gain: Option<Ratio>,
}

/// Valor de una etiqueta genérica.
#[derive(Debug, Clone)]
pub enum Value {
    Text(String),
    Picture(Picture),
}

#[derive(Default)]
pub struct Collector {
    pub common: Common,
    // `commonOrigin` de los campos de valor único y de las listas.
    origin_title: Option<u32>,
    origin_artist: Option<u32>,
    origin_artists: Option<u32>,
    origin_album: Option<u32>,
    origin_year: Option<u32>,
    origin_genre: Option<u32>,
    origin_picture: Option<u32>,
    origin_rg: [Option<u32>; 3],
}

/// Singleton: `prio1 <= prio0` gana (el último con la misma prioridad sobrescribe).
fn set_single<T>(slot: &mut Option<T>, origin: &mut Option<u32>, prio: u32, v: T) {
    if prio <= origin.unwrap_or(1000) {
        *slot = Some(v);
        *origin = Some(prio);
    }
}

/// Lista única: misma prioridad añade si no está; mejor prioridad reemplaza.
fn set_list<T: PartialEq>(list: &mut Vec<T>, origin: &mut Option<u32>, prio: u32, v: T) {
    let prio0 = origin.unwrap_or(1000);
    if prio == prio0 {
        if !list.contains(&v) {
            list.push(v);
        }
    } else if prio < prio0 {
        *list = vec![v];
        *origin = Some(prio);
    }
}

/// `joinArtists`.
fn join_artists(a: &[String]) -> String {
    if a.len() > 2 {
        format!("{} & {}", a[..a.len() - 1].join(", "), a[a.len() - 1])
    } else {
        a.join(" & ")
    }
}

/// `CommonTagMapper.normalizeTrack`.
fn normalize_track(v: &str) -> TrackNo {
    let mut parts = v.split('/');
    let nz = |s: Option<&str>| {
        s.and_then(js::parse_int)
            .filter(|n| *n != 0.0 && !n.is_nan())
    };
    TrackNo {
        no: nz(parts.next()),
        of: nz(parts.next()),
    }
}

/// `toRatio`.
fn to_ratio(v: &str) -> Ratio {
    let ps: Vec<String> = v.split(' ').map(|p| js::trim(p).to_lowercase()).collect();
    let x = ps.first().map(|p| js::parse_float(p)).unwrap_or(f64::NAN);
    if ps.len() == 2 && ps[1] == "db" {
        Ratio {
            db: x,
            ratio: 10f64.powf(x / 10.0),
        }
    } else {
        Ratio {
            db: 10.0 * x.log10(),
            ratio: x,
        }
    }
}

impl Collector {
    /// `postMap` + `setGenericTag` para una etiqueta genérica `id` de prioridad `prio`.
    pub fn add(&mut self, prio: u32, id: &str, value: Value) {
        let text = match &value {
            Value::Text(s) => Some(s.clone()),
            Value::Picture(_) => None,
        };
        let c = &mut self.common;
        match (id, text) {
            ("artist", Some(v)) => {
                // handleSingularArtistTag
                if self.origin_artist == Some(prio) {
                    self.add(ARTIFICIAL, "artists", Value::Text(v));
                    return;
                }
                if c.artists.is_empty() {
                    set_list(
                        &mut c.artists,
                        &mut self.origin_artists,
                        ARTIFICIAL,
                        v.clone(),
                    );
                }
                set_single(&mut c.artist, &mut self.origin_artist, prio, v);
            }
            ("artists", Some(v)) => {
                // handlePluralArtistTag
                if (c.artist.is_none() || self.origin_artist == Some(ARTIFICIAL))
                    && !c.artists.contains(&v)
                {
                    let mut values = c.artists.clone();
                    values.push(v.clone());
                    let joined = join_artists(&values);
                    set_single(&mut c.artist, &mut self.origin_artist, ARTIFICIAL, joined);
                }
                set_list(&mut c.artists, &mut self.origin_artists, prio, v);
            }
            ("picture", _) => {
                if let Value::Picture(mut p) = value {
                    // postFixPicture: sin datos, fuera; sin tipo, por los primeros bytes.
                    if p.data.is_empty() {
                        return;
                    }
                    if p.format.is_empty() {
                        match sniff_image(&p.data) {
                            Some(m) => p.format = m.to_owned(),
                            None => return,
                        }
                    }
                    p.format = p.format.to_lowercase();
                    if p.format == "image/jpg" {
                        p.format = "image/jpeg".into();
                    }
                    set_list(&mut c.picture, &mut self.origin_picture, prio, p);
                }
            }
            ("totaltracks", Some(v)) => c.track.of = js::parse_int(&v).filter(|n| !n.is_nan()),
            ("totaldiscs", Some(v)) => c.disk.of = js::parse_int(&v).filter(|n| !n.is_nan()),
            ("track", Some(v)) | ("disk", Some(v)) => {
                let slot = if id == "track" {
                    &mut c.track
                } else {
                    &mut c.disk
                };
                let of = slot.of;
                let mut n = normalize_track(&v);
                if of.is_some() {
                    n.of = of;
                }
                *slot = n;
            }
            ("year", Some(v)) => {
                let y = js::parse_int(&v).unwrap_or(f64::NAN);
                set_single(&mut c.year, &mut self.origin_year, prio, y);
            }
            ("date", Some(v)) => {
                let head: String = v
                    .encode_utf16()
                    .take(4)
                    .collect::<Vec<u16>>()
                    .iter()
                    .map(|u| char::from_u32(*u as u32).unwrap_or('\u{fffd}'))
                    .collect();
                if let Some(y) = js::parse_int(&head).filter(|n| !n.is_nan()) {
                    c.year = Some(y);
                }
            }
            ("title", Some(v)) => set_single(&mut c.title, &mut self.origin_title, prio, v),
            ("album", Some(v)) => set_single(&mut c.album, &mut self.origin_album, prio, v),
            ("genre", Some(v)) => set_list(&mut c.genre, &mut self.origin_genre, prio, v),
            ("replaygain_track_gain", Some(v)) => set_single(
                &mut c.replaygain_track_gain,
                &mut self.origin_rg[0],
                prio,
                to_ratio(&v),
            ),
            ("replaygain_track_peak", Some(v)) => set_single(
                &mut c.replaygain_track_peak,
                &mut self.origin_rg[1],
                prio,
                to_ratio(&v),
            ),
            ("replaygain_album_gain", Some(v)) => set_single(
                &mut c.replaygain_album_gain,
                &mut self.origin_rg[2],
                prio,
                to_ratio(&v),
            ),
            // El resto de campos no los usa src/local.js.
            _ => {}
        }
    }
}

/// `fileTypeFromBuffer` para las imágenes habituales.
fn sniff_image(d: &[u8]) -> Option<&'static str> {
    if d.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if d.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if d.starts_with(b"GIF8") {
        Some("image/gif")
    } else if d.len() >= 12 && &d[0..4] == b"RIFF" && &d[8..12] == b"WEBP" {
        Some("image/webp")
    } else if d.starts_with(b"BM") {
        Some("image/bmp")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artists_like_music_metadata() {
        let mut c = Collector::default();
        c.add(NATIVE, "artist", Value::Text("A".into()));
        c.add(NATIVE, "artist", Value::Text("B".into()));
        c.add(NATIVE, "artist", Value::Text("A".into()));
        assert_eq!(c.common.artist.as_deref(), Some("A"));
        assert_eq!(c.common.artists, ["A", "B"]);

        let mut c = Collector::default();
        c.add(NATIVE, "artists", Value::Text("X".into()));
        c.add(NATIVE, "artists", Value::Text("Y".into()));
        c.add(NATIVE, "artists", Value::Text("Z".into()));
        assert_eq!(c.common.artist.as_deref(), Some("X, Y & Z"));
        assert_eq!(c.common.artists, ["X", "Y", "Z"]);
    }

    #[test]
    fn tracks_and_ratios() {
        let mut c = Collector::default();
        c.add(NATIVE, "totaltracks", Value::Text("9".into()));
        c.add(NATIVE, "track", Value::Text("2/12".into()));
        assert_eq!(
            c.common.track,
            TrackNo {
                no: Some(2.0),
                of: Some(9.0)
            }
        );
        c.add(NATIVE, "disk", Value::Text("0/3".into()));
        assert_eq!(
            c.common.disk,
            TrackNo {
                no: None,
                of: Some(3.0)
            }
        );
        let r = to_ratio("-6.50 dB");
        assert_eq!(r.db, -6.5);
        let r = to_ratio("0.988");
        assert_eq!(r.ratio, 0.988);
        c.add(NATIVE, "date", Value::Text("2021-05-04".into()));
        assert_eq!(c.common.year, Some(2021.0));
        c.add(NATIVE, "title", Value::Text("uno".into()));
        c.add(NATIVE, "title", Value::Text("dos".into()));
        assert_eq!(c.common.title.as_deref(), Some("dos"));
    }
}
