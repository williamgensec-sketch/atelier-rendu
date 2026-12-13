//! Starting values of the Adaptive Look (design doc §5); tuned with `look.validate`.

/// References averaged for a prediction.
pub const K: usize = 3;
/// Added to a distance before inverting it into a weight, so an exact match doesn't divide by zero.
pub const EPS: f64 = 1e-3;
/// Fewest references `look.learn` accepts.
pub const MIN_REFS: usize = 3;
/// Photos written per history step.
pub const CHUNK: usize = 200;
/// Seconds between two captures that start a new sequence.
pub const SEQ_GAP_S: i64 = 90;
/// Metres between two captures that start a new sequence.
pub const SEQ_DIST_M: f64 = 200.0;
/// Share of a photo's brightness gap to its sequence that harmonizing removes.
pub const HARMONIZE_FACTOR: f64 = 0.5;
/// Largest exposure change harmonizing makes, in EV.
pub const HARMONIZE_MAX_EV: f64 = 0.5;
/// Fingerprint distance (standardized units) past which a photo is a deliberate change of scene.
pub const SCENE_CHANGE_DIST: f64 = 2.5;
/// Clipping beyond the automatic settings' that the highlight check tolerates (share of pixels).
pub const CLIP_MARGIN: f64 = 0.005;
/// Exposure taken off per highlight-check step, in EV.
pub const CLIP_STEP_EV: f64 = 0.15;
/// Highlights taken off per highlight-check step.
pub const CLIP_STEP_HIGHLIGHTS: f64 = 10.0;
/// Most highlight-check steps.
pub const CLIP_MAX_ITERS: usize = 4;
/// Score from which a photo is flagged for review.
pub const REVIEW_THRESHOLD: u8 = 60;
