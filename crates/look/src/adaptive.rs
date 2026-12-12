//! The settings that change from photo to photo: tone, presence and white balance.

use std::ops::{Add, Mul, Sub};

use lightcraft_develop::{DevelopSettings, WbMode, controls};
use serde::{Deserialize, Serialize};

const TEMP_MIN: f64 = 2000.0;
const TEMP_MAX: f64 = 50000.0;
const TINT_MAX: f64 = 150.0;

/// The per-photo ("adaptive") settings. White balance is in mireds (1e6 / kelvin), where equal
/// steps look like equal colour shifts, so deltas can be averaged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Adaptive {
    pub exposure: f64,
    pub contrast: f64,
    pub highlights: f64,
    pub shadows: f64,
    pub whites: f64,
    pub blacks: f64,
    pub vibrance: f64,
    pub saturation: f64,
    pub mired: f64,
    pub tint: f64,
}

impl Adaptive {
    fn zip(self, o: Self, f: impl Fn(f64, f64) -> f64) -> Self {
        Self {
            exposure: f(self.exposure, o.exposure),
            contrast: f(self.contrast, o.contrast),
            highlights: f(self.highlights, o.highlights),
            shadows: f(self.shadows, o.shadows),
            whites: f(self.whites, o.whites),
            blacks: f(self.blacks, o.blacks),
            vibrance: f(self.vibrance, o.vibrance),
            saturation: f(self.saturation, o.saturation),
            mired: f(self.mired, o.mired),
            tint: f(self.tint, o.tint),
        }
    }
}

impl Add for Adaptive {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        self.zip(o, |a, b| a + b)
    }
}

impl Sub for Adaptive {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        self.zip(o, |a, b| a - b)
    }
}

impl Mul<f64> for Adaptive {
    type Output = Self;
    fn mul(self, k: f64) -> Self {
        self.zip(self, |a, _| a * k)
    }
}

/// Kelvin to mireds; a temperature that isn't positive reads as the warmest the slider allows.
pub fn mired(kelvin: f64) -> f64 {
    1e6 / if kelvin.is_finite() && kelvin > 0.0 { kelvin } else { TEMP_MIN }
}

/// The adaptive settings of `s`.
pub fn extract(s: &DevelopSettings) -> Adaptive {
    Adaptive {
        exposure: s.light.exposure,
        contrast: s.light.contrast,
        highlights: s.light.highlights,
        shadows: s.light.shadows,
        whites: s.light.whites,
        blacks: s.light.blacks,
        vibrance: s.color.vibrance,
        saturation: s.color.saturation,
        mired: mired(s.wb.temp),
        tint: s.wb.tint,
    }
}

/// Writes `a` into `s`, each value clamped to its slider's range; white balance becomes Custom.
/// The engine normalizes the white balance scale (`normalize_wb`) before calling this.
pub fn apply(s: &mut DevelopSettings, a: &Adaptive) {
    for (id, v) in [
        ("light.exposure", a.exposure),
        ("light.contrast", a.contrast),
        ("light.highlights", a.highlights),
        ("light.shadows", a.shadows),
        ("light.whites", a.whites),
        ("light.blacks", a.blacks),
        ("color.vibrance", a.vibrance),
        ("color.saturation", a.saturation),
    ] {
        controls::set(s, id, v);
    }
    let kelvin = if a.mired.is_finite() && a.mired > 0.0 { 1e6 / a.mired } else { TEMP_MAX };
    s.wb.temp = kelvin.clamp(TEMP_MIN, TEMP_MAX);
    s.wb.tint = if a.tint.is_finite() { a.tint.clamp(-TINT_MAX, TINT_MAX) } else { 0.0 };
    s.wb.mode = WbMode::Custom;
}
