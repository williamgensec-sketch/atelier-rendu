//! The style: what every photo of the look shares, copied from the master reference.

use lightcraft_develop::{DevelopSettings, ToneCurve};

/// Copies the master's style onto `target`: profile, treatment, curves, colour mixer, point colours,
/// B&W mix, grading, effects, vignette, grain (keeping the target's own grain seed), detail,
/// calibration, channel mixer and section toggles. Light, presence, white balance, HDR, optics,
/// geometry, crop, orientation and every local edit stay the target's.
pub fn copy_style(target: &mut DevelopSettings, master: &DevelopSettings) {
    target.profile = master.profile.clone();
    target.treatment = master.treatment;
    target.curve = master.curve.clone();
    target.mixer = master.mixer;
    target.point_colors = master.point_colors.clone();
    target.bw_mix = master.bw_mix;
    target.grading = master.grading;
    target.effects = master.effects;
    target.vignette = master.vignette;
    let seed = target.grain.seed;
    target.grain = master.grain;
    target.grain.seed = seed;
    target.detail = master.detail;
    target.calibration = master.calibration;
    target.channel_mixer = master.channel_mixer;
    target.disabled_sections = master.disabled_sections.clone();
}

/// The style groups in which `a` and `b` differ, by name (grain seeds aside).
pub fn style_differences(a: &DevelopSettings, b: &DevelopSettings) -> Vec<&'static str> {
    let grain = |s: &DevelopSettings| (s.grain.amount, s.grain.size, s.grain.roughness);
    [
        ("profile", a.profile != b.profile),
        ("treatment", a.treatment != b.treatment),
        ("curve", a.curve != b.curve),
        ("mixer", a.mixer != b.mixer),
        ("pointColors", a.point_colors != b.point_colors),
        ("bwMix", a.bw_mix != b.bw_mix),
        ("grading", a.grading != b.grading),
        ("effects", a.effects != b.effects),
        ("vignette", a.vignette != b.vignette),
        ("grain", grain(a) != grain(b)),
        ("detail", a.detail != b.detail),
        ("calibration", a.calibration != b.calibration),
        ("channelMixer", a.channel_mixer != b.channel_mixer),
        ("disabledSections", a.disabled_sections != b.disabled_sections),
    ]
    .into_iter()
    .filter_map(|(name, differs)| differs.then_some(name))
    .collect()
}

/// The same curve, its bend scaled by `amount` (1 = as is, 1.15 = 15 % more marked, 0.85 = 15 %
/// gentler): each point moves towards or away from the diagonal in the same proportion and the
/// parametric regions scale alike, so the shape and the order of the points stay. Points stay in 0–1.
pub fn scale_curve(curve: &ToneCurve, amount: f64) -> ToneCurve {
    let mut c = curve.clone();
    for pts in [&mut c.master, &mut c.red, &mut c.green, &mut c.blue] {
        for p in pts.iter_mut() {
            p.y = (p.x + amount * (p.y - p.x)).clamp(0.0, 1.0);
        }
    }
    c.highlights = (c.highlights * amount).clamp(-100.0, 100.0);
    c.lights = (c.lights * amount).clamp(-100.0, 100.0);
    c.darks = (c.darks * amount).clamp(-100.0, 100.0);
    c.shadows = (c.shadows * amount).clamp(-100.0, 100.0);
    c
}
