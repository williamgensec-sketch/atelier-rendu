//! Contrast and depth matching. A render's *signature* is how its tones are spread (a few points of
//! its displayed-luminance distribution: global contrast) and how much local contrast it has at a
//! fine and a coarse scale (depth: what Clarity and Dehaze change). The fit moves the tone, Clarity
//! and Dehaze sliders and the bend of the tone curve (never its shape) so a photo's signature comes closer to the one the person gave the references
//! it resembles, within limits, so the *effect* of their edits carries over rather than the slider
//! values.

use lightcraft_raster::Rgba8;
use serde::{Deserialize, Serialize};

use crate::params::{LOCAL_WEIGHT, TONE_ITERS, TONE_LIMITS, TONE_STEPS};

/// Where the tone spread is read: shares of the pixels darker than each point.
pub const QUANTILES: [f64; 7] = [0.01, 0.05, 0.25, 0.5, 0.75, 0.95, 0.99];

/// Components of a [`Signature`]: the 7 [`QUANTILES`], then fine and coarse local contrast.
pub const COMPONENTS: usize = 9;

/// A render's contrast signature (see the module doc).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Signature {
    /// Displayed luminance (0–1) at each of [`QUANTILES`].
    pub tones: [f64; 7],
    /// Mean |luma − its blur| at a radius of about 0.5 % of the long edge (fine detail).
    pub local_fine: f64,
    /// Mean |small blur − large blur| at about 3 % of the long edge (volumes, depth).
    pub local_coarse: f64,
}

impl Signature {
    fn weighted(&self) -> [f64; COMPONENTS] {
        let t = self.tones;
        [t[0], t[1], t[2], t[3], t[4], t[5], t[6], LOCAL_WEIGHT * self.local_fine, LOCAL_WEIGHT * self.local_coarse]
    }
}

/// The sliders the fit moves, in the order of [`TONE_STEPS`] and [`TONE_LIMITS`].
/// [`CURVE_AMOUNT`] is not a slider: the bend of the master's tone curve, in percent (100 = as the
/// master has it), scaled with [`crate::style::scale_curve`] so the curve keeps its shape.
pub const SLIDERS: [&str; 9] = [
    "light.exposure",
    "light.contrast",
    "light.blacks",
    "light.shadows",
    "light.highlights",
    "light.whites",
    "effects.clarity",
    "effects.dehaze",
    CURVE_AMOUNT,
];

/// The tone curve's bend among [`SLIDERS`].
pub const CURVE_AMOUNT: &str = "curve.amount";

/// Number of [`SLIDERS`].
pub const S: usize = SLIDERS.len();

/// Values of [`SLIDERS`].
pub type Sliders = [f64; S];

/// A render as the fit judges it: its signature, and its clipped and crushed shares.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Measure {
    pub signature: Signature,
    /// Share of pixels with a channel at 254 or above.
    pub clipped: f64,
    /// Share of pixels whose channels are all at 1 or below.
    pub crushed: f64,
}

fn box_blur(src: &[f64], w: usize, h: usize, r: usize) -> Vec<f64> {
    // separable box blur through running sums, edges clamped
    let pass = |src: &[f64], len: usize, count: usize, stride: usize, step: usize| -> Vec<f64> {
        let mut out = vec![0.0; src.len()];
        for line in 0..count {
            let at = |i: isize| src[line * stride + (i.clamp(0, len as isize - 1) as usize) * step];
            let mut sum: f64 = (-(r as isize)..=r as isize).map(at).sum();
            let norm = (2 * r + 1) as f64;
            for i in 0..len as isize {
                out[line * stride + i as usize * step] = sum / norm;
                sum += at(i + r as isize + 1) - at(i - r as isize);
            }
        }
        out
    };
    let rows = pass(src, w, h, w, 1);
    pass(&rows, h, w, 1, w)
}

/// Measures an 8-bit sRGB render. An empty image reads as all zeros.
pub fn measure(img: &Rgba8) -> Measure {
    let (w, h) = (img.width, img.height);
    let n = img.data.len();
    if n == 0 || w * h != n {
        return Measure::default();
    }
    let mut hist = [0u64; 256];
    let mut luma = Vec::with_capacity(n);
    let (mut clipped, mut crushed) = (0usize, 0usize);
    for p in &img.data {
        let y = (0.299 * f64::from(p[0]) + 0.587 * f64::from(p[1]) + 0.114 * f64::from(p[2])) / 255.0;
        hist[(y * 255.0).round().clamp(0.0, 255.0) as usize] += 1;
        luma.push(y);
        if p[0] >= 254 || p[1] >= 254 || p[2] >= 254 {
            clipped += 1;
        }
        if p[0] <= 1 && p[1] <= 1 && p[2] <= 1 {
            crushed += 1;
        }
    }
    let mut tones = [0.0; 7];
    for (o, q) in tones.iter_mut().zip(QUANTILES) {
        let rank = ((n - 1) as f64 * q).round() as u64;
        let mut seen = 0u64;
        for (v, c) in hist.iter().enumerate() {
            seen += c;
            if seen > rank {
                *o = v as f64 / 255.0;
                break;
            }
        }
    }
    let edge = w.max(h) as f64;
    let (r_fine, r_coarse) = (((edge * 0.005).round() as usize).max(1), ((edge * 0.03).round() as usize).max(2));
    let fine = box_blur(&luma, w, h, r_fine);
    let coarse = box_blur(&luma, w, h, r_coarse);
    let mean_abs = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum::<f64>() / n as f64;
    Measure {
        signature: Signature { tones, local_fine: mean_abs(&luma, &fine), local_coarse: mean_abs(&fine, &coarse) },
        clipped: clipped as f64 / n as f64,
        crushed: crushed as f64 / n as f64,
    }
}

/// Root-mean-square distance between two signatures (local contrast weighted by [`LOCAL_WEIGHT`]).
pub fn gap(a: &Signature, b: &Signature) -> f64 {
    let (a, b) = (a.weighted(), b.weighted());
    (a.iter().zip(&b).map(|(x, y)| (x - y).powi(2)).sum::<f64>() / COMPONENTS as f64).sqrt()
}

/// Solves `m · x = v` by Gaussian elimination with partial pivoting; `None` when singular.
fn solve(mut m: [[f64; S]; S], mut v: [f64; S]) -> Option<[f64; S]> {
    for col in 0..S {
        let pivot = (col..S).max_by(|a, b| m[*a][col].abs().total_cmp(&m[*b][col].abs()))?;
        if m[pivot][col].abs() < 1e-12 {
            return None;
        }
        m.swap(col, pivot);
        v.swap(col, pivot);
        for row in col + 1..S {
            let f = m[row][col] / m[col][col];
            for k in col..S {
                m[row][k] -= f * m[col][k];
            }
            v[row] -= f * v[col];
        }
    }
    let mut x = [0.0; S];
    for row in (0..S).rev() {
        let s: f64 = (row + 1..S).map(|k| m[row][k] * x[k]).sum();
        x[row] = (v[row] - s) / m[row][row];
    }
    x.iter().all(|e| e.is_finite()).then_some(x)
}

/// What the fit may not make worse: clipped and crushed shares above these.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guards {
    pub max_clipped: f64,
    pub max_crushed: f64,
}

/// Moves the [`SLIDERS`] from `start` (rendering as `at_start`) towards a render whose signature is
/// `target`, at most [`TONE_LIMITS`] away from `start`: damped Gauss–Newton steps on slopes measured
/// by nudging each slider, each kept only when it brings the signature closer without clipping or
/// crushing more than `guards` allow (or than `start` already did). `eval` renders and measures
/// given slider values. Returns the sliders and their measure; `start` and `at_start` when nothing
/// comes closer.
pub fn fit(start: Sliders, at_start: Measure, target: &Signature, guards: Guards, eval: &mut dyn FnMut(&Sliders) -> Measure) -> (Sliders, Measure) {
    let max_clipped = guards.max_clipped.max(at_start.clipped);
    let max_crushed = guards.max_crushed.max(at_start.crushed);
    let tgt = target.weighted();
    let (mut x, mut cur) = (start, at_start);
    for _ in 0..TONE_ITERS {
        let err = gap(&cur.signature, target);
        if err < 1e-3 {
            break;
        }
        let now = cur.signature.weighted();
        // slopes per step of each slider, so every column is on a comparable scale
        let mut jac = [[0.0; S]; COMPONENTS];
        for k in 0..S {
            if TONE_LIMITS[k] <= 0.0 {
                continue; // a slider the fit leaves alone
            }
            let mut probe = x;
            let step = if x[k] + TONE_STEPS[k] <= start[k] + TONE_LIMITS[k] { TONE_STEPS[k] } else { -TONE_STEPS[k] };
            probe[k] += step;
            let t = eval(&probe).signature.weighted();
            for (q, row) in jac.iter_mut().enumerate() {
                row[k] = (t[q] - now[q]) * step.signum();
            }
        }
        let mut jtj = [[0.0; S]; S];
        let mut jtr = [0.0; S];
        for a in 0..S {
            for b in 0..S {
                jtj[a][b] = (0..COMPONENTS).map(|q| jac[q][a] * jac[q][b]).sum();
            }
            jtr[a] = (0..COMPONENTS).map(|q| jac[q][a] * (tgt[q] - now[q])).sum();
        }
        // damping: the sliders overlap (exposure moves every point), so the step stays modest
        let lambda = 1e-6 + 0.1 * (0..S).map(|a| jtj[a][a]).sum::<f64>() / S as f64;
        for (a, row) in jtj.iter_mut().enumerate() {
            row[a] += lambda;
        }
        let Some(u) = solve(jtj, jtr) else { break };
        let mut improved = false;
        for scale in [1.0, 0.5] {
            let mut next = x;
            for k in 0..S {
                next[k] = (x[k] + scale * u[k] * TONE_STEPS[k]).clamp(start[k] - TONE_LIMITS[k], start[k] + TONE_LIMITS[k]);
            }
            if next == x {
                break;
            }
            let m = eval(&next);
            if gap(&m.signature, target) < err && m.clipped <= max_clipped && m.crushed <= max_crushed {
                (x, cur) = (next, m);
                improved = true;
                break;
            }
        }
        if !improved {
            break;
        }
    }
    (x, cur)
}

impl Signature {
    fn from_weighted(m: [f64; COMPONENTS]) -> Signature {
        Signature { tones: [m[0], m[1], m[2], m[3], m[4], m[5], m[6]], local_fine: m[7] / LOCAL_WEIGHT, local_coarse: m[8] / LOCAL_WEIGHT }
    }

    /// `self − other`, component by component (a change of signature).
    pub fn minus(&self, other: &Signature) -> Signature {
        let (a, b) = (self.weighted(), other.weighted());
        Signature::from_weighted(std::array::from_fn(|i| a[i] - b[i]))
    }

    /// `self + other`, component by component.
    pub fn plus(&self, other: &Signature) -> Signature {
        let (a, b) = (self.weighted(), other.weighted());
        Signature::from_weighted(std::array::from_fn(|i| a[i] + b[i]))
    }

    /// `self + t · (other − self)`.
    pub fn towards(&self, other: &Signature, t: f64) -> Signature {
        let (a, b) = (self.weighted(), other.weighted());
        Signature::from_weighted(std::array::from_fn(|i| a[i] + t * (b[i] - a[i])))
    }
}

/// Mean of signatures weighted as given; `None` for no weight.
pub fn weighted_mean<'a>(near: impl Iterator<Item = (f64, &'a Signature)>) -> Option<Signature> {
    let (mut sum, mut weights) = ([0.0; COMPONENTS], 0.0);
    for (w, s) in near {
        for (acc, v) in sum.iter_mut().zip(s.weighted()) {
            *acc += w * v;
        }
        weights += w;
    }
    if weights <= 0.0 {
        return None;
    }
    Some(Signature::from_weighted(sum.map(|s| s / weights)))
}
