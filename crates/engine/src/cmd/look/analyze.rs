//! One photo as the Adaptive Look sees it: its automatic settings, fingerprint and render measures.

use std::sync::Arc;

use lightcraft_catalog::PhotoId;
use lightcraft_develop::{DevelopSettings, WbMode, controls};
use lightcraft_look::adaptive::mired;
use lightcraft_look::fingerprint::{Exif, Fingerprint, fingerprint};
use lightcraft_look::measure::{RenderStats, render_stats, scene_stats};
use lightcraft_look::tones::{self, CURVE_AMOUNT, Guards, SLIDERS, Signature, Sliders};
use lightcraft_look::{Adaptive, extract};
use lightcraft_pipeline::{RenderRequest, SourceInfo};
use lightcraft_raster::Rgb32f;

use crate::Session;
use crate::media::SourceLevel;

/// Long edge of the renders the Adaptive Look measures.
pub(crate) const MEASURE_EDGE: usize = 512;
/// Long edge of the renders contrast and depth are measured and fitted on (the fit renders a few
/// dozen times per photo).
pub(crate) const CONTRAST_EDGE: usize = 256;

pub(crate) struct Analysis {
    pub src: Arc<Rgb32f>,
    pub info: SourceInfo,
    pub base_adaptive: Adaptive,
    pub fingerprint: Fingerprint,
    pub base_render: RenderStats,
    /// Contrast measures of the automatic settings' render (what the fit may not crush beyond).
    pub base_contrast: tones::Measure,
    pub as_shot_mired: f64,
    pub auto_mired: f64,
}

/// `d` with its white balance on the photo's own scale (what the sliders write).
pub(crate) fn normalized(mut d: DevelopSettings, info: &SourceInfo) -> DevelopSettings {
    lightcraft_pipeline::local::normalize_wb(&mut d, info);
    d
}

pub(crate) fn measure(src: &Rgb32f, info: &SourceInfo, d: &DevelopSettings) -> RenderStats {
    render_stats(&render_image(src, info, d))
}

/// Contrast and depth measures ([`tones::measure`]) of a [`CONTRAST_EDGE`] render.
pub(crate) fn contrast_of(src: &Rgb32f, info: &SourceInfo, d: &DevelopSettings) -> tones::Measure {
    tones::measure(&lightcraft_pipeline::render(src, info, d, &RenderRequest::fit(CONTRAST_EDGE, CONTRAST_EDGE)).image)
}

/// [`measure`] and [`contrast_of`].
pub(crate) fn measure_all(src: &Rgb32f, info: &SourceInfo, d: &DevelopSettings) -> (RenderStats, tones::Measure) {
    (measure(src, info, d), contrast_of(src, info, d))
}

fn sliders_of(d: &DevelopSettings) -> Sliders {
    [
        d.light.exposure,
        d.light.contrast,
        d.light.blacks,
        d.light.shadows,
        d.light.highlights,
        d.light.whites,
        d.effects.clarity,
        d.effects.dehaze,
        100.0,
    ]
}

/// `d` with the fitted sliders, its curve `curve` bent by the fitted amount.
fn with_sliders(d: &DevelopSettings, curve: &lightcraft_develop::ToneCurve, x: &Sliders) -> DevelopSettings {
    let mut out = d.clone();
    for (id, v) in SLIDERS.iter().zip(x) {
        if *id == CURVE_AMOUNT {
            out.curve = lightcraft_look::style::scale_curve(curve, v / 100.0);
        } else {
            controls::set(&mut out, id, *v);
        }
    }
    out
}

/// Brings `d`'s contrast and depth closer to `target` ([`tones::fit`]): tone sliders, Clarity,
/// Dehaze and the bend of `d`'s own curve, within limits, clipping and crushing no more than the
/// automatic settings did (plus a margin). Returns the final render's measures.
pub(crate) fn match_contrast(a: &Analysis, d: &mut DevelopSettings, target: &Signature) -> (RenderStats, tones::Measure) {
    use lightcraft_look::params::{CLIP_MARGIN, CRUSH_MARGIN};
    let curve = d.curve.clone();
    let start = sliders_of(d);
    let at_start = contrast_of(&a.src, &a.info, d);
    let guards = Guards { max_clipped: a.base_contrast.clipped + CLIP_MARGIN, max_crushed: a.base_contrast.crushed + CRUSH_MARGIN };
    let (x, _) = tones::fit(start, at_start, target, guards, &mut |x| contrast_of(&a.src, &a.info, &with_sliders(d, &curve, x)));
    if x != start {
        *d = with_sliders(d, &curve, &x);
    }
    measure_all(&a.src, &a.info, d)
}

/// Analyses photo `id`; `Err` when its preview cannot be read (offline drive, missing file).
pub(crate) fn analyze(s: &mut Session, id: PhotoId) -> Result<Analysis, String> {
    analyze_many(s, &[id]).pop().map(|(_, r)| r).unwrap_or(Err("no such photo".into()))
}

/// Photos decoded together (in parallel); small, so a batch's previews stay few in memory.
pub(crate) const BATCH: usize = 16;

/// Previews of `ids` (at most [`BATCH`] at a time is the caller's job), decoded in parallel.
pub(crate) fn previews(s: &mut Session, ids: &[PhotoId]) -> Vec<(PhotoId, Result<(Arc<Rgb32f>, SourceInfo), String>)> {
    s.sources_now(ids, SourceLevel::Thumb)
}

/// [`analyze`] for several photos, their previews decoded in parallel.
pub(crate) fn analyze_many(s: &mut Session, ids: &[PhotoId]) -> Vec<(PhotoId, Result<Analysis, String>)> {
    previews(s, ids)
        .into_iter()
        .map(|(id, r)| {
            let photo = s.catalog.photo(id).cloned();
            (id, r.and_then(|(src, info)| analyze_loaded(photo.as_deref().ok_or("no such photo")?, src, info)))
        })
        .collect()
}

/// [`analyze`] of `photo` from its decoded preview; needs no [`Session`].
pub(crate) fn analyze_loaded(photo: &lightcraft_catalog::Photo, src: Arc<Rgb32f>, info: SourceInfo) -> Result<Analysis, String> {
    let as_shot = normalized(DevelopSettings::default(), &info);
    let mut base = as_shot.clone();
    let (temp, tint) = lightcraft_pipeline::auto::auto_wb(&src, &info);
    base.wb.mode = WbMode::Auto;
    base.wb.temp = temp;
    base.wb.tint = tint;
    let a = lightcraft_pipeline::auto::auto_tone(&src, &info, &base);
    base.light.exposure = a.exposure;
    base.light.contrast = a.contrast;
    base.light.highlights = a.highlights;
    base.light.shadows = a.shadows;
    base.light.whites = a.whites;
    base.light.blacks = a.blacks;
    base.color.vibrance = a.vibrance;
    base.color.saturation = a.saturation;
    let mut scene = scene_stats(&src);
    if let Some(ev) = lightcraft_pipeline::auto::scene_log_mean(&src, &info, &base) {
        scene.log_mean_ev = ev;
    }
    let m = &photo.meta;
    let exif = Exif {
        iso: m.iso,
        exposure_s: m.exposure_time.or_else(|| lightcraft_catalog::parse_shutter_seconds(&m.shutter)),
        aperture: m.aperture,
        captured: photo.captured.clone(),
        flash: m.flash,
    };
    let auto_mired = mired(temp);
    let (base_render, base_contrast) = measure_all(&src, &info, &base);
    Ok(Analysis {
        fingerprint: Fingerprint { wb_kelvin: Some(!info.relative_wb), ..fingerprint(&exif, &scene, auto_mired) },
        base_adaptive: extract(&base),
        base_render,
        base_contrast,
        as_shot_mired: mired(lightcraft_pipeline::auto::current_wb(&info, &as_shot).0),
        auto_mired,
        src,
        info,
    })
}

/// The measuring render itself (8-bit sRGB).
pub(crate) fn render_image(src: &Rgb32f, info: &SourceInfo, d: &DevelopSettings) -> lightcraft_raster::Rgba8 {
    lightcraft_pipeline::render(src, info, d, &RenderRequest::fit(MEASURE_EDGE, MEASURE_EDGE)).image
}
