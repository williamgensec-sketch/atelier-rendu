//! Adaptive Look: learn a look from a few photos the person developed by hand, and develop every
//! other photo towards it with settings of its own.
//!
//! The look is learnt as the *difference* between each reference's automatic settings and the
//! person's own ("delta"), plus one shared style (curve, colour, grain…). A photo gets its own
//! automatic settings, the deltas of the references it resembles most, and the style. This crate
//! is pure logic: measuring images, predicting, grouping and scoring. The engine loads previews,
//! renders and writes settings.
#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

pub mod adaptive;
pub mod fingerprint;
pub mod measure;
pub mod params;
pub mod profile;
pub mod score;
pub mod sequence;
pub mod style;
pub mod tones;

pub use adaptive::{Adaptive, apply, extract};
pub use style::{copy_style, style_differences};
