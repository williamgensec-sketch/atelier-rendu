//! One photo as the Adaptive Look sees it: its automatic settings, fingerprint and render measures.

use std::sync::Arc;

use lightcraft_catalog::PhotoId;
use lightcraft_develop::{DevelopSettings, WbMode};
use lightcraft_look::adaptive::mired;
use lightcraft_look::fingerprint::{Exif, Fingerprint, fingerprint};
use lightcraft_look::measure::{RenderStats, render_stats, scene_stats};
use lightcraft_look::{Adaptive, extract};
use lightcraft_pipeline::{RenderRequest, SourceInfo};
use lightcraft_raster::Rgb32f;

use crate::Session;
use crate::media::SourceLevel;

/// Long edge of the renders the Adaptive Look measures.
pub(crate) const MEASURE_EDGE: usize = 512;

pub(crate) struct Analysis {
    pub src: Arc<Rgb32f>,
    pub info: SourceInfo,
    pub base_adaptive: Adaptive,
    pub fingerprint: Fingerprint,
    pub base_render: RenderStats,
    pub as_shot_mired: f64,
    pub auto_mired: f64,
}

/// `d` with its white balance on the photo's own scale (what the sliders write).
pub(crate) fn normalized(mut d: DevelopSettings, info: &SourceInfo) -> DevelopSettings {
    lightcraft_pipeline::local::normalize_wb(&mut d, info);
    d
}

pub(crate) fn measure(src: &Rgb32f, info: &SourceInfo, d: &DevelopSettings) -> RenderStats {
    render_stats(&lightcraft_pipeline::render(src, info, d, &RenderRequest::fit(MEASURE_EDGE, MEASURE_EDGE)).image)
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
    Ok(Analysis {
        fingerprint: Fingerprint { wb_kelvin: Some(!info.relative_wb), ..fingerprint(&exif, &scene, auto_mired) },
        base_adaptive: extract(&base),
        base_render: measure(&src, &info, &base),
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
