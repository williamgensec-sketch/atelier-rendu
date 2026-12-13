//! What the Adaptive Look measures on images: the scene (linear previews) and the result
//! (8-bit sRGB renders), and how far two renders are apart (CIEDE2000).

use lightcraft_raster::{Rgb32f, Rgba8};
use serde::{Deserialize, Serialize};

/// Middle grey, the reference of [`SceneStats::log_mean_ev`].
const MID_GREY: f64 = 0.18;
const FLOOR: f64 = 1e-6;

/// Measures of a linear, scene-referred preview.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneStats {
    /// Log-average luminance in EV above middle grey.
    pub log_mean_ev: f64,
    /// log2(p99 / p1) of luminance.
    pub range_ev: f64,
    /// Share of pixels with a channel at or above 0.99.
    pub clipped: f64,
    /// Mean of (max − min) / max over the pixels.
    pub chroma: f64,
}

/// Measures of an 8-bit sRGB render.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderStats {
    /// log2 of the geometric mean of linear luminance.
    pub log_mean: f64,
    /// Share of pixels with a channel at 254 or above.
    pub clipped: f64,
    /// Variance of the 3×3 Laplacian of luma (0..1 scale).
    pub sharpness: f64,
}

fn luminance(r: f64, g: f64, b: f64) -> f64 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn percentile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let i = ((sorted.len() - 1) as f64 * q).round() as usize;
    sorted[i.min(sorted.len() - 1)]
}

/// Measures a linear preview. An empty image measures as all zeros.
pub fn scene_stats(img: &Rgb32f) -> SceneStats {
    let n = img.data.len();
    if n == 0 {
        return SceneStats::default();
    }
    let mut lums = Vec::with_capacity(n);
    let (mut log_sum, mut clipped, mut chroma) = (0.0, 0usize, 0.0);
    for p in &img.data {
        let [r, g, b] = p.map(|c| if c.is_finite() { f64::from(c).max(0.0) } else { 0.0 });
        let y = luminance(r, g, b).max(FLOOR);
        log_sum += y.log2();
        lums.push(y);
        if r >= 0.99 || g >= 0.99 || b >= 0.99 {
            clipped += 1;
        }
        let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
        chroma += (mx - mn) / (mx + FLOOR);
    }
    lums.sort_by(f64::total_cmp);
    SceneStats {
        log_mean_ev: log_sum / n as f64 - MID_GREY.log2(),
        range_ev: (percentile(&lums, 0.99) / percentile(&lums, 0.01)).log2(),
        clipped: clipped as f64 / n as f64,
        chroma: chroma / n as f64,
    }
}

fn srgb_to_linear(v: u8) -> f64 {
    let c = f64::from(v) / 255.0;
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

/// Measures an 8-bit sRGB render. An empty image measures as all zeros.
pub fn render_stats(img: &Rgba8) -> RenderStats {
    let n = img.data.len();
    if n == 0 {
        return RenderStats::default();
    }
    let (mut log_sum, mut clipped) = (0.0, 0usize);
    let mut luma = Vec::with_capacity(n);
    for p in &img.data {
        let y = luminance(srgb_to_linear(p[0]), srgb_to_linear(p[1]), srgb_to_linear(p[2]));
        log_sum += y.max(FLOOR).log2();
        if p[0] >= 254 || p[1] >= 254 || p[2] >= 254 {
            clipped += 1;
        }
        luma.push((0.299 * f64::from(p[0]) + 0.587 * f64::from(p[1]) + 0.114 * f64::from(p[2])) / 255.0);
    }
    let (w, h) = (img.width, img.height);
    let mut lap = Vec::new();
    for y in 1..h.saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let at = |xx: usize, yy: usize| luma[yy * w + xx];
            lap.push(at(x - 1, y) + at(x + 1, y) + at(x, y - 1) + at(x, y + 1) - 4.0 * at(x, y));
        }
    }
    let sharpness = if lap.is_empty() {
        0.0
    } else {
        let mean = lap.iter().sum::<f64>() / lap.len() as f64;
        lap.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / lap.len() as f64
    };
    RenderStats { log_mean: log_sum / n as f64, clipped: clipped as f64 / n as f64, sharpness }
}

/// An sRGB pixel to CIELAB (D65 white).
pub fn srgb8_to_lab(px: [u8; 3]) -> [f64; 3] {
    let [r, g, b] = px.map(srgb_to_linear);
    let x = (0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b) / 0.950_47;
    let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175 * b;
    let z = (0.019_333_9 * r + 0.119_192 * g + 0.950_304_1 * b) / 1.088_83;
    let f = |t: f64| if t > 216.0 / 24389.0 { t.cbrt() } else { (24389.0 / 27.0 * t + 16.0) / 116.0 };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// CIEDE2000 colour difference (kL = kC = kH = 1).
pub fn delta_e_2000(lab1: [f64; 3], lab2: [f64; 3]) -> f64 {
    use std::f64::consts::PI;
    let [l1, a1, b1] = lab1;
    let [l2, a2, b2] = lab2;
    let c_bar = ((a1 * a1 + b1 * b1).sqrt() + (a2 * a2 + b2 * b2).sqrt()) / 2.0;
    let g = 0.5 * (1.0 - (c_bar.powi(7) / (c_bar.powi(7) + 25f64.powi(7))).sqrt());
    let (a1p, a2p) = ((1.0 + g) * a1, (1.0 + g) * a2);
    let (c1p, c2p) = ((a1p * a1p + b1 * b1).sqrt(), (a2p * a2p + b2 * b2).sqrt());
    let hue = |b: f64, a: f64| {
        if b == 0.0 && a == 0.0 {
            0.0
        } else {
            let h = b.atan2(a).to_degrees();
            if h < 0.0 { h + 360.0 } else { h }
        }
    };
    let (h1p, h2p) = (hue(b1, a1p), hue(b2, a2p));
    let dlp = l2 - l1;
    let dcp = c2p - c1p;
    let dhp = if c1p * c2p == 0.0 {
        0.0
    } else if (h2p - h1p).abs() <= 180.0 {
        h2p - h1p
    } else if h2p - h1p > 180.0 {
        h2p - h1p - 360.0
    } else {
        h2p - h1p + 360.0
    };
    let dhp_big = 2.0 * (c1p * c2p).sqrt() * (dhp.to_radians() / 2.0).sin();
    let lp_bar = (l1 + l2) / 2.0;
    let cp_bar = (c1p + c2p) / 2.0;
    let hp_bar = if c1p * c2p == 0.0 {
        h1p + h2p
    } else if (h1p - h2p).abs() <= 180.0 {
        (h1p + h2p) / 2.0
    } else if h1p + h2p < 360.0 {
        (h1p + h2p + 360.0) / 2.0
    } else {
        (h1p + h2p - 360.0) / 2.0
    };
    let t =
        1.0 - 0.17 * (hp_bar - 30.0).to_radians().cos() + 0.24 * (2.0 * hp_bar).to_radians().cos() + 0.32 * (3.0 * hp_bar + 6.0).to_radians().cos()
            - 0.20 * (4.0 * hp_bar - 63.0).to_radians().cos();
    let d_theta = 30.0 * (-((hp_bar - 275.0) / 25.0).powi(2)).exp();
    let rc = 2.0 * (cp_bar.powi(7) / (cp_bar.powi(7) + 25f64.powi(7))).sqrt();
    let sl = 1.0 + 0.015 * (lp_bar - 50.0).powi(2) / (20.0 + (lp_bar - 50.0).powi(2)).sqrt();
    let sc = 1.0 + 0.045 * cp_bar;
    let sh = 1.0 + 0.015 * cp_bar * t;
    let rt = -(2.0 * d_theta * PI / 180.0).sin() * rc;
    ((dlp / sl).powi(2) + (dcp / sc).powi(2) + (dhp_big / sh).powi(2) + rt * (dcp / sc) * (dhp_big / sh)).sqrt()
}

/// Mean CIEDE2000 difference between two renders of the same size; `None` when sizes differ or empty.
pub fn mean_delta_e(a: &Rgba8, b: &Rgba8) -> Option<f64> {
    if a.width != b.width || a.height != b.height || a.data.is_empty() {
        return None;
    }
    let sum: f64 = a
        .data
        .iter()
        .zip(&b.data)
        .map(|(p, q)| if p == q { 0.0 } else { delta_e_2000(srgb8_to_lab([p[0], p[1], p[2]]), srgb8_to_lab([q[0], q[1], q[2]])) })
        .sum();
    Some(sum / a.data.len() as f64)
}
