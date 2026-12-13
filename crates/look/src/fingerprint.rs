//! A photo's fingerprint: what it was shot like and what its scene looks like, used to find the
//! references it resembles.

use chrono::{NaiveDateTime, Timelike};
use serde::{Deserialize, Serialize};

use crate::measure::SceneStats;

/// Components of a fingerprint: log2 ISO, log2 exposure time, log2 f-number, time of day (sine,
/// cosine), flash, log-mean EV, dynamic range EV, clipped share, chroma, automatic white balance (mireds).
pub const N: usize = 11;

/// Capture metadata the fingerprint reads; every field may be missing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Exif {
    pub iso: Option<u32>,
    pub exposure_s: Option<f64>,
    pub aperture: Option<f32>,
    /// ISO 8601 local capture time.
    pub captured: Option<String>,
    pub flash: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Fingerprint {
    /// `None` where the metadata is missing.
    pub values: [Option<f64>; N],
    /// ISO, exposure time, aperture or capture time is missing.
    pub missing_exif: bool,
    /// Whether the photo's white balance is in Kelvin (raw) or relative to the camera's (JPEG,
    /// HEIC…): white balance changes only carry between photos on the same scale. `None`: unknown.
    #[serde(default)]
    pub wb_kelvin: Option<bool>,
}

/// Parses an ISO 8601 local time with or without seconds (and ignores fractions and zones after them).
pub fn parse_captured(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim();
    let head = s.get(..19).unwrap_or(s);
    NaiveDateTime::parse_from_str(head, "%Y-%m-%dT%H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(s.get(..16).unwrap_or(s), "%Y-%m-%dT%H:%M"))
        .ok()
}

fn finite(v: f64) -> Option<f64> {
    v.is_finite().then_some(v)
}

pub fn fingerprint(exif: &Exif, scene: &SceneStats, auto_mired: f64) -> Fingerprint {
    let iso = exif.iso.filter(|v| *v > 0).and_then(|v| finite(f64::from(v).log2()));
    let time = exif.exposure_s.filter(|v| *v > 0.0).and_then(|v| finite(v.log2()));
    let aperture = exif.aperture.filter(|v| *v > 0.0).and_then(|v| finite(f64::from(v).log2()));
    let when = exif.captured.as_deref().and_then(parse_captured);
    let angle = when.map(|t| f64::from(t.hour() * 60 + t.minute()) / 1440.0 * std::f64::consts::TAU);
    Fingerprint {
        values: [
            iso,
            time,
            aperture,
            angle.map(f64::sin),
            angle.map(f64::cos),
            exif.flash.map(|f| if f { 1.0 } else { 0.0 }),
            finite(scene.log_mean_ev),
            finite(scene.range_ev),
            finite(scene.clipped),
            finite(scene.chroma),
            finite(auto_mired),
        ],
        missing_exif: iso.is_none() || time.is_none() || aperture.is_none() || when.is_none(),
        wb_kelvin: None,
    }
}
