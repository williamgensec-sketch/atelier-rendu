//! Sequences: photos taken moments apart at the same place, whose brightness should match.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::fingerprint::{N, parse_captured};
use crate::params::{HARMONIZE_FACTOR, HARMONIZE_MAX_EV, SCENE_CHANGE_DIST, SEQ_DIST_M, SEQ_GAP_S};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SeqItem {
    pub id: u64,
    pub captured: Option<String>,
    /// (latitude, longitude) in degrees.
    pub gps: Option<(f64, f64)>,
    /// Standardized fingerprint (`Profile::standardize`).
    pub std_fp: [f64; N],
    /// `RenderStats::log_mean` of the photo's render with its predicted settings.
    pub log_mean: f64,
}

fn metres(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (la1, la2) = (a.0.to_radians(), b.0.to_radians());
    let (dla, dlo) = (la2 - la1, (b.1 - a.1).to_radians());
    let h = (dla / 2.0).sin().powi(2) + la1.cos() * la2.cos() * (dlo / 2.0).sin().powi(2);
    2.0 * 6_371_000.0 * h.sqrt().min(1.0).asin()
}

/// Groups photos into sequences, each in capture order. A photo without a readable capture time is
/// a sequence of its own.
pub fn sequences(items: &[SeqItem]) -> Vec<Vec<u64>> {
    let mut timed: Vec<(chrono::NaiveDateTime, &SeqItem)> = Vec::new();
    let mut out: Vec<Vec<u64>> = Vec::new();
    for it in items {
        match it.captured.as_deref().and_then(parse_captured) {
            Some(t) => timed.push((t, it)),
            None => out.push(vec![it.id]),
        }
    }
    timed.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
    let mut current: Vec<u64> = Vec::new();
    let mut prev: Option<(chrono::NaiveDateTime, &SeqItem)> = None;
    for (t, it) in timed {
        if let Some((pt, pit)) = prev {
            let gap = (t - pt).num_seconds() > SEQ_GAP_S;
            let far = matches!((pit.gps, it.gps), (Some(a), Some(b)) if metres(a, b) > SEQ_DIST_M);
            if gap || far {
                out.push(std::mem::take(&mut current));
            }
        }
        current.push(it.id);
        prev = Some((t, it));
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

fn dist(a: &[f64; N], b: &[f64; N]) -> f64 {
    a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f64>().sqrt()
}

/// An exposure correction (EV) per photo that pulls each photo of a sequence halfway toward the
/// sequence's median brightness, at most `HARMONIZE_MAX_EV`; zero for a photo alone, and for one
/// whose fingerprint is far from the sequence's medoid (a deliberate change of scene).
pub fn harmonize(items: &[SeqItem], seqs: &[Vec<u64>]) -> HashMap<u64, f64> {
    let by_id: HashMap<u64, &SeqItem> = items.iter().map(|i| (i.id, i)).collect();
    let mut out: HashMap<u64, f64> = items.iter().map(|i| (i.id, 0.0)).collect();
    for seq in seqs {
        let members: Vec<&SeqItem> = seq.iter().filter_map(|id| by_id.get(id).copied()).collect();
        if members.len() < 2 {
            continue;
        }
        let mut lums: Vec<f64> = members.iter().map(|m| m.log_mean).collect();
        lums.sort_by(f64::total_cmp);
        let mid = lums.len() / 2;
        let median = if lums.len().is_multiple_of(2) { (lums[mid - 1] + lums[mid]) / 2.0 } else { lums[mid] };
        let medoid = members
            .iter()
            .min_by(|a, b| {
                let sa: f64 = members.iter().map(|m| dist(&a.std_fp, &m.std_fp)).sum();
                let sb: f64 = members.iter().map(|m| dist(&b.std_fp, &m.std_fp)).sum();
                sa.total_cmp(&sb)
            })
            .map(|m| m.std_fp);
        for m in &members {
            let changed_scene = medoid.is_some_and(|c| dist(&m.std_fp, &c) > SCENE_CHANGE_DIST);
            let correction = if changed_scene { 0.0 } else { (-HARMONIZE_FACTOR * (m.log_mean - median)).clamp(-HARMONIZE_MAX_EV, HARMONIZE_MAX_EV) };
            out.insert(m.id, correction);
        }
    }
    out
}
