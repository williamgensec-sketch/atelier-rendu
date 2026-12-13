use lightcraft_look::params::TONE_LIMITS;
use lightcraft_look::tones::{Guards, Measure, S, Signature, Sliders, fit, gap, measure};
use lightcraft_raster::{Image, Rgba8};

fn image(w: usize, px: impl Fn(usize, usize) -> u8) -> Rgba8 {
    let data = (0..w * w).map(|i| {
        let v = px(i % w, i / w);
        [v, v, v, 255]
    });
    Image { width: w, height: w, data: data.collect() }
}

#[test]
fn a_brighter_render_has_higher_tones() {
    let dark = measure(&image(64, |x, _| (x * 2) as u8));
    let bright = measure(&image(64, |x, _| (x * 2 + 100) as u8));
    for (d, b) in dark.signature.tones.iter().zip(bright.signature.tones) {
        assert!(b > *d);
    }
}

#[test]
fn texture_and_volumes_read_as_local_contrast() {
    let flat = measure(&image(128, |_, _| 120)).signature;
    let fine = measure(&image(128, |x, y| if (x + y) % 2 == 0 { 140 } else { 100 })).signature;
    let blobs = measure(&image(128, |x, y| if (x / 16 + y / 16) % 2 == 0 { 170 } else { 70 })).signature;
    assert!(fine.local_fine > flat.local_fine);
    assert!(blobs.local_coarse > fine.local_coarse, "large shapes are depth, not fine detail");
}

/// A stand-in renderer: exposure lifts every tone, contrast spreads them, clarity adds local contrast.
fn model(x: &Sliders) -> Measure {
    let base = [0.05, 0.1, 0.3, 0.45, 0.6, 0.8, 0.9];
    let mut tones = [0.0; 7];
    for (t, b) in tones.iter_mut().zip(base) {
        *t = (b + 0.1 * x[0] + 0.002 * x[1] * (b - 0.45)).clamp(0.0, 1.0);
    }
    let clipped = tones.iter().filter(|t| **t >= 1.0).count() as f64 / 7.0;
    Measure { signature: Signature { tones, local_fine: 0.02, local_coarse: 0.03 + 0.0005 * x[6] }, clipped, crushed: 0.0 }
}

const OPEN: Guards = Guards { max_clipped: 1.0, max_crushed: 1.0 };

#[test]
fn fit_brings_the_signature_closer_without_leaving_the_limits() {
    let start = [0.0; S];
    // a target far beyond the limits: brighter, much more contrast and depth
    let mut target = model(&[2.0, 90.0, 0.0, 0.0, 0.0, 0.0, 80.0, 0.0, 0.0]).signature;
    target.tones = target.tones.map(|t| t.min(0.99));
    let (x, m) = fit(start, model(&start), &target, OPEN, &mut |x| model(x));
    assert!(gap(&m.signature, &target) < gap(&model(&start).signature, &target));
    for k in 0..S {
        assert!((x[k] - start[k]).abs() <= TONE_LIMITS[k] + 1e-9, "slider {k} at {}", x[k]);
    }
    assert!(x[1] > 0.0 && x[6] > 0.0, "contrast and clarity go up: {x:?}");
}

#[test]
fn fit_keeps_the_start_when_every_step_would_clip_more() {
    let start = [0.0; S];
    let target = model(&[0.7, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]).signature;
    let clipping = |x: &Sliders| Measure { clipped: if x == &[0.0; S] { 0.0 } else { 0.5 }, ..model(x) };
    let guards = Guards { max_clipped: 0.01, max_crushed: 1.0 };
    let (x, _) = fit(start, clipping(&start), &target, guards, &mut |x| clipping(x));
    assert_eq!(x, start);
}

#[test]
fn scaling_the_curve_keeps_its_shape() {
    use lightcraft_develop::ToneCurve;
    use lightcraft_look::style::scale_curve;
    let mut s_curve = ToneCurve { darks: -20.0, lights: 25.0, ..ToneCurve::default() };
    s_curve.master = [(0.0, 0.0), (0.25, 0.18), (0.5, 0.5), (0.75, 0.83), (1.0, 1.0)].map(|(x, y)| lightcraft_geom::Point { x, y }).to_vec();
    let bend = |c: &ToneCurve| c.master.iter().map(|p| (p.y - p.x).abs()).sum::<f64>();
    let more = scale_curve(&s_curve, 1.15);
    let less = scale_curve(&s_curve, 0.85);
    assert!(bend(&more) > bend(&s_curve) && bend(&less) < bend(&s_curve));
    assert_eq!(scale_curve(&s_curve, 1.0), s_curve);
    for c in [&more, &less] {
        assert!(c.master.windows(2).all(|w| w[0].y <= w[1].y), "points stay in order");
        for (a, b) in c.master.iter().zip(&s_curve.master) {
            assert_eq!((a.y - a.x).signum(), (b.y - b.x).signum(), "each point stays on its side of the diagonal");
        }
        assert!(c.darks < 0.0 && c.lights > 0.0);
    }
}
