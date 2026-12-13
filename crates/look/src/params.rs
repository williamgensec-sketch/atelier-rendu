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
/// Gauss–Newton steps of the contrast and depth fit ([`crate::tones::fit`]).
pub const TONE_ITERS: usize = 2;
/// Nudge of each fitted slider when measuring its effect (exposure in EV, the curve's bend in percent, the others in slider units).
pub const TONE_STEPS: [f64; 9] = [0.25, 10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 10.0, 5.0];
/// Furthest the fit moves each slider from the predicted value, so a photo never gets aberrant
/// settings. 0 leaves a slider to the prediction: exposure, shadows and highlights are predicted
/// well from the references' deltas, and freeing them let the fit trade brightness for contrast.
pub const TONE_LIMITS: [f64; 9] = [0.0, 30.0, 30.0, 0.0, 0.0, 30.0, 30.0, 25.0, 15.0];
/// Weight of local contrast against the tone spread in a signature's distance.
pub const LOCAL_WEIGHT: f64 = 4.0;
/// Crushed blacks beyond the automatic settings' that the fit tolerates (share of pixels).
pub const CRUSH_MARGIN: f64 = 0.005;
/// Signature distance left after the fit from which a photo is flagged: its contrast or depth could
/// not be brought close to the references' within the limits.
pub const TONE_REVIEW_GAP: f64 = 0.06;
/// How far a photo's contrast target may lean from "the person's change from automatic" towards
/// "the references' result" (0 = only the change, 1 = only the result): `look.learn` tries each on
/// the references (each predicted from the others) and keeps the one closest to the person's edits.
pub const CONTRAST_PULLS: [f64; 3] = [0.0, 0.3, 0.6];
/// Share by which the contrast fit must lower that error before `look.learn` turns it on.
pub const CONTRAST_MIN_GAIN: f64 = 0.03;
