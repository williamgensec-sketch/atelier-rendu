//! The review score: how much a photo needs the person's eye, and why.

use serde::{Deserialize, Serialize};

use crate::params::{REVIEW_THRESHOLD, TONE_REVIEW_GAP};

/// Keyword every flagged photo gets; bands go one level below it.
pub const REVIEW_KEYWORD: &str = "Adaptive Look|Review";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    BigCorrection,
    Clipped,
    MixedLight,
    Blurry,
    FarFromReferences,
    MissingExif,
    ContrastFar,
}

impl Reason {
    pub fn text(&self) -> &'static str {
        match self {
            Reason::BigCorrection => "exposure corrected by more than 2 EV",
            Reason::Clipped => "highlights still clipped",
            Reason::MixedLight => "mixed light: automatic and as-shot white balance disagree",
            Reason::Blurry => "much less sharp than the rest of its sequence",
            Reason::FarFromReferences => "unlike every reference",
            Reason::MissingExif => "capture data missing",
            Reason::ContrastFar => "contrast or depth still far from the references' within the limits",
        }
    }

    fn weight(&self) -> u32 {
        match self {
            Reason::BigCorrection => 35,
            Reason::Clipped => 25,
            Reason::MixedLight => 20,
            Reason::Blurry => 30,
            Reason::FarFromReferences => 25,
            Reason::MissingExif => 10,
            Reason::ContrastFar => 25,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScoreInput {
    /// The final Exposure slider (0 = as shot).
    pub final_exposure: f64,
    /// Clipped share of the final render.
    pub clipped: f64,
    pub auto_mired: f64,
    pub as_shot_mired: f64,
    pub sharpness: f64,
    /// Median sharpness of the photo's sequence, when it has at least three photos.
    pub seq_median_sharpness: Option<f64>,
    /// Distance to the closest reference and the profile's far threshold.
    pub nearest: f64,
    pub far_threshold: f64,
    pub missing_exif: bool,
    /// Distance left between the render's contrast signature and the target's (`None`: no target).
    pub contrast_gap: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Score {
    pub value: u8,
    pub reasons: Vec<Reason>,
}

pub fn score(i: &ScoreInput) -> Score {
    let checks = [
        (Reason::BigCorrection, i.final_exposure.abs() > 2.0),
        (Reason::Clipped, i.clipped > 0.01),
        (Reason::MixedLight, (i.auto_mired - i.as_shot_mired).abs() > 40.0),
        (Reason::Blurry, i.seq_median_sharpness.is_some_and(|m| i.sharpness < 0.35 * m)),
        (Reason::FarFromReferences, i.nearest > i.far_threshold),
        (Reason::MissingExif, i.missing_exif),
        (Reason::ContrastFar, i.contrast_gap.is_some_and(|g| g > TONE_REVIEW_GAP)),
    ];
    let reasons: Vec<Reason> = checks.into_iter().filter_map(|(r, hit)| hit.then_some(r)).collect();
    let value = reasons.iter().map(Reason::weight).sum::<u32>().min(100) as u8;
    Score { value, reasons }
}

/// The review keywords for a score: none below `REVIEW_THRESHOLD`, else the review keyword and its band.
pub fn review_keywords(score: u8) -> Vec<String> {
    review_keywords_at(score, REVIEW_THRESHOLD)
}

/// [`review_keywords`] with another threshold; a flagged score under 60 gets no band.
pub fn review_keywords_at(score: u8, threshold: u8) -> Vec<String> {
    if score < threshold {
        return Vec::new();
    }
    let mut out = vec![REVIEW_KEYWORD.to_string()];
    if score >= 80 {
        out.push(format!("{REVIEW_KEYWORD}|80-100"));
    } else if score >= 60 {
        out.push(format!("{REVIEW_KEYWORD}|60-79"));
    }
    out
}

/// Whether `keyword` is one the Adaptive Look writes (so a new run may take it off).
pub fn is_review_keyword(keyword: &str) -> bool {
    keyword == REVIEW_KEYWORD || keyword.starts_with(&format!("{REVIEW_KEYWORD}|"))
}
