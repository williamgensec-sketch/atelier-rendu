use lightcraft_develop::DevelopSettings;
use lightcraft_look::Adaptive;
use lightcraft_look::fingerprint::{Exif, Fingerprint, fingerprint};
use lightcraft_look::measure::SceneStats;
use lightcraft_look::profile::{Profile, Reference};

fn fp(log_mean_ev: f64, iso: u32, hour: u32) -> Fingerprint {
    let exif = Exif {
        iso: Some(iso),
        exposure_s: Some(1.0 / 125.0),
        aperture: Some(4.0),
        captured: Some(format!("2026-05-01T{hour:02}:10:00")),
        flash: Some(false),
    };
    fingerprint(&exif, &SceneStats { log_mean_ev, range_ev: 6.0, clipped: 0.01, chroma: 0.2 }, 180.0)
}

fn delta(exposure: f64) -> Adaptive {
    Adaptive { exposure, ..Default::default() }
}

/// Three night references that the person darkened and three day ones they brightened.
fn profile() -> Profile {
    let mut refs = Vec::new();
    for (i, (ev, iso, hour, d)) in
        [(-4.0, 6400, 22, -0.5), (-3.6, 3200, 23, -0.5), (-4.4, 6400, 21, -0.5), (0.5, 100, 12, 0.3), (0.8, 200, 13, 0.3), (0.2, 100, 11, 0.3)]
            .into_iter()
            .enumerate()
    {
        refs.push(Reference { id: i as u64 + 1, fingerprint: fp(ev, iso, hour), delta: delta(d), signature: None, auto_signature: None });
    }
    Profile::build(1, DevelopSettings::default(), refs)
}

#[test]
fn predict_returns_exact_delta_on_a_reference() {
    let p = profile();
    let got = p.predict(&p.references[3].fingerprint);
    assert!((got.delta.exposure - 0.3).abs() < 1e-3, "{}", got.delta.exposure);
    assert!(got.nearest < 1e-9);
}

#[test]
fn predict_prefers_similar_references() {
    let p = profile();
    assert!(p.predict(&fp(-3.9, 5000, 22)).delta.exposure < 0.0);
    assert!(p.predict(&fp(0.4, 160, 12)).delta.exposure > 0.0);
}

#[test]
fn fingerprint_without_exif_is_imputed_not_nan() {
    let p = profile();
    let f = fingerprint(&Exif::default(), &SceneStats::default(), 200.0);
    assert!(f.missing_exif);
    assert!(p.standardize(&f).iter().all(|v| v.is_finite()));
    let got = p.predict(&f);
    assert!(got.delta.exposure.is_finite() && got.nearest.is_finite());
}

#[test]
fn far_threshold_flags_a_photo_unlike_every_reference() {
    let p = profile();
    let alien = fp(9.0, 51200, 4);
    assert!(p.predict(&alien).nearest > p.far_threshold());
    assert!(p.predict(&p.references[0].fingerprint).nearest <= p.far_threshold());
}

#[test]
fn profile_survives_json_round_trip() {
    let p = profile();
    let json = serde_json::to_string(&p).unwrap();
    let back: Profile = serde_json::from_str(&json).unwrap();
    assert_eq!(back, p);
    assert_eq!(back.id(), p.id());
    let mut other = profile();
    other.references[0].delta.exposure = 2.0;
    assert_ne!(other.id(), p.id());
}

fn with_scale(mut f: Fingerprint, kelvin: bool) -> Fingerprint {
    f.wb_kelvin = Some(kelvin);
    f
}

/// Raw references (Kelvin white balance) warmed by 20 mireds; one JPEG reference (white balance
/// relative to the camera's), closest of all, left neutral.
fn mixed_profile() -> Profile {
    let wb = |exposure, mired| Adaptive { exposure, mired, ..Default::default() };
    let refs = vec![
        Reference { id: 1, fingerprint: with_scale(fp(0.0, 100, 12), true), delta: wb(0.3, 20.0), signature: None, auto_signature: None },
        Reference { id: 2, fingerprint: with_scale(fp(0.3, 200, 13), true), delta: wb(0.3, 20.0), signature: None, auto_signature: None },
        Reference { id: 3, fingerprint: with_scale(fp(-0.3, 100, 11), true), delta: wb(0.3, 20.0), signature: None, auto_signature: None },
        Reference { id: 4, fingerprint: with_scale(fp(1.0, 100, 12), false), delta: wb(0.3, 0.0), signature: None, auto_signature: None },
    ];
    Profile::build(1, DevelopSettings::default(), refs)
}

#[test]
fn predict_takes_white_balance_only_from_references_on_the_same_scale() {
    let p = mixed_profile();
    // a raw photo most like the JPEG reference still gets the raw references' white balance
    let raw = p.predict(&with_scale(fp(1.0, 100, 12), true));
    assert!((raw.delta.mired - 20.0).abs() < 1e-6, "{}", raw.delta.mired);
}

#[test]
fn predict_without_a_reference_on_the_same_scale_leaves_white_balance_alone() {
    let refs: Vec<Reference> = mixed_profile().references.into_iter().filter(|r| r.id != 4).collect();
    let p = Profile::build(1, DevelopSettings::default(), refs);
    let jpeg = p.predict(&with_scale(fp(0.0, 100, 12), false));
    assert_eq!(jpeg.delta.mired, 0.0);
    assert!(jpeg.delta.exposure > 0.2, "exposure still transfers: {}", jpeg.delta.exposure);
}
