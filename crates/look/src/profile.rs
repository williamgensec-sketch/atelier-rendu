//! The learnt look: references (fingerprint and delta), the shared style, and how to predict a
//! photo's delta from the references it resembles.

use lightcraft_develop::DevelopSettings;
use serde::{Deserialize, Serialize};

use crate::Adaptive;
use crate::fingerprint::{Fingerprint, N};
use crate::params::{EPS, K};
use crate::tones::{Signature, weighted_mean};

/// Format of `profile.json`.
pub const VERSION: u32 = 1;
/// The prediction method; a photo developed by another algorithm is developed again.
pub const ALGORITHM: u32 = 2;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reference {
    pub id: u64,
    pub fingerprint: Fingerprint,
    /// The person's adaptive settings minus the reference's automatic ones.
    pub delta: Adaptive,
    /// The contrast signature of the reference as the person developed it (`None` in profiles
    /// learnt before contrast matching: learn again to use it).
    #[serde(default)]
    pub signature: Option<Signature>,
    /// The signature of the reference with its automatic settings, so the person's change of
    /// contrast and depth is `signature − auto_signature`.
    #[serde(default)]
    pub auto_signature: Option<Signature>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub version: u32,
    pub algorithm: u32,
    /// The reference whose style every photo gets.
    pub master: u64,
    pub style: DevelopSettings,
    pub references: Vec<Reference>,
    /// Per-component mean and spread of the references' fingerprints (standardization).
    pub mean: [f64; N],
    pub std: [f64; N],
    pub k: usize,
    /// Contrast and depth fit: `None` keeps it off (it did not bring the references closer to the
    /// person's own edits when learning); else how far targets lean towards the references' result
    /// ([`ContrastTarget::pull`]).
    #[serde(default)]
    pub contrast_pull: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContrastTarget {
    /// The person's change of signature from the automatic settings'.
    pub change: Signature,
    /// The signature the person ended with.
    pub result: Signature,
    /// How far the target leans from the change towards the result (0–1).
    pub pull: f64,
}

impl ContrastTarget {
    /// The signature a photo whose automatic settings render as `auto` aims for: the person's
    /// change from automatic, pulled by [`Self::pull`] towards the references' result, so a flat
    /// photo gets more and an already contrasty one less.
    pub fn for_photo(&self, auto: &Signature) -> Signature {
        auto.plus(&self.change).towards(&self.result, self.pull)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prediction {
    pub delta: Adaptive,
    /// Distance to the closest reference, in standardized units.
    pub nearest: f64,
    /// Contrast and depth of the closest references (those that have them): how the person changed
    /// the signature from the automatic settings', and the signature they ended with. `None` when
    /// the profile's contrast fit is off.
    pub contrast: Option<ContrastTarget>,
}

fn distance(a: &[f64; N], b: &[f64; N]) -> f64 {
    a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f64>().sqrt()
}

impl Profile {
    pub fn build(master: u64, style: DevelopSettings, references: Vec<Reference>) -> Self {
        let mut mean = [0.0; N];
        let mut std = [1.0; N];
        for i in 0..N {
            let vals: Vec<f64> = references.iter().filter_map(|r| r.fingerprint.values[i]).collect();
            if vals.is_empty() {
                continue;
            }
            let m = vals.iter().sum::<f64>() / vals.len() as f64;
            let sd = (vals.iter().map(|v| (v - m).powi(2)).sum::<f64>() / vals.len() as f64).sqrt();
            mean[i] = m;
            std[i] = if sd > 1e-9 { sd } else { 1.0 };
        }
        Self { version: VERSION, algorithm: ALGORITHM, master, style, references, mean, std, k: K, contrast_pull: None }
    }

    /// A stable identifier of this profile's content (FNV-1a of its JSON), to tell runs apart.
    pub fn id(&self) -> String {
        let json = serde_json::to_vec(self).unwrap_or_default();
        let hash = json.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3));
        format!("{hash:016x}")
    }

    /// The fingerprint in standardized units; a missing component reads as the references' mean (0).
    pub fn standardize(&self, f: &Fingerprint) -> [f64; N] {
        let mut out = [0.0; N];
        for (i, o) in out.iter_mut().enumerate() {
            if let Some(v) = f.values[i] {
                *o = (v - self.mean[i]) / self.std[i];
            }
        }
        out
    }

    /// The delta of the `k` closest references, weighted by 1 / (distance + EPS). The white balance
    /// comes from the `k` closest references whose white balance is on the photo's scale (Kelvin or
    /// relative), and is left alone when there is none.
    pub fn predict(&self, f: &Fingerprint) -> Prediction {
        let me = self.standardize(f);
        let mut all: Vec<(f64, &Reference)> = self.references.iter().map(|r| (distance(&me, &self.standardize(&r.fingerprint)), r)).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let Some(nearest) = all.first().map(|n| n.0) else {
            return Prediction { delta: Adaptive::default(), nearest: f64::INFINITY, contrast: None };
        };
        let k = self.k.max(1);
        let mut delta = weighted(all.iter().take(k));
        let same_scale = |r: &Reference| match (f.wb_kelvin, r.fingerprint.wb_kelvin) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        };
        let wb = weighted(all.iter().filter(|(_, r)| same_scale(r)).take(k));
        (delta.mired, delta.tint) = (wb.mired, wb.tint);
        let with: Vec<(f64, Signature, Signature)> =
            all.iter().filter_map(|(d, r)| Some((1.0 / (d + EPS), r.signature?, r.auto_signature?))).take(k).collect();
        let changes: Vec<(f64, Signature)> = with.iter().map(|(w, s, a)| (*w, s.minus(a))).collect();
        let contrast = weighted_mean(changes.iter().map(|(w, c)| (*w, c)))
            .zip(weighted_mean(with.iter().map(|(w, s, _)| (*w, s))))
            .zip(self.contrast_pull)
            .map(|((change, result), pull)| ContrastTarget { change, result, pull });
        Prediction { delta, nearest, contrast }
    }

    /// 95th percentile of the distances between references; beyond it a photo is unlike them all.
    pub fn far_threshold(&self) -> f64 {
        let fps: Vec<[f64; N]> = self.references.iter().map(|r| self.standardize(&r.fingerprint)).collect();
        let mut d: Vec<f64> = Vec::new();
        for i in 0..fps.len() {
            for j in i + 1..fps.len() {
                d.push(distance(&fps[i], &fps[j]));
            }
        }
        if d.is_empty() {
            return f64::INFINITY;
        }
        d.sort_by(f64::total_cmp);
        d[(((d.len() - 1) as f64) * 0.95).round() as usize]
    }
}

/// Mean of the references' deltas weighted by 1 / (distance + EPS); zero for none.
fn weighted<'a>(near: impl Iterator<Item = &'a (f64, &'a Reference)>) -> Adaptive {
    let (mut sum, mut weights) = (Adaptive::default(), 0.0);
    for (d, r) in near {
        let w = 1.0 / (d + EPS);
        sum = sum + r.delta * w;
        weights += w;
    }
    if weights > 0.0 { sum * (1.0 / weights) } else { Adaptive::default() }
}
