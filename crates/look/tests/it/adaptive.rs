use lightcraft_develop::DevelopSettings;
use lightcraft_look::{Adaptive, apply, copy_style, extract, style_differences};

fn edited() -> DevelopSettings {
    let mut s = DevelopSettings::default();
    s.light.exposure = 0.85;
    s.light.contrast = 12.0;
    s.light.highlights = -40.0;
    s.light.shadows = 33.0;
    s.light.whites = 5.0;
    s.light.blacks = -8.0;
    s.color.vibrance = 20.0;
    s.color.saturation = -4.0;
    s.wb.temp = 6100.0;
    s.wb.tint = 7.0;
    s
}

#[test]
fn extract_then_apply_round_trips() {
    let s = edited();
    let mut out = DevelopSettings::default();
    apply(&mut out, &extract(&s));
    let (a, b) = (extract(&s), extract(&out));
    for (x, y) in [
        (a.exposure, b.exposure),
        (a.contrast, b.contrast),
        (a.highlights, b.highlights),
        (a.shadows, b.shadows),
        (a.whites, b.whites),
        (a.blacks, b.blacks),
        (a.vibrance, b.vibrance),
        (a.saturation, b.saturation),
        (a.tint, b.tint),
    ] {
        assert!((x - y).abs() < 1e-6, "{x} vs {y}");
    }
    assert!((out.wb.temp - s.wb.temp).abs() < 0.5);
}

#[test]
fn apply_delta_clamps_to_control_ranges() {
    let mut out = DevelopSettings::default();
    apply(&mut out, &Adaptive { exposure: 9.0, highlights: -300.0, mired: 1.0, tint: 400.0, ..Default::default() });
    assert_eq!(out.light.exposure, 5.0);
    assert_eq!(out.light.highlights, -100.0);
    assert_eq!(out.wb.temp, 50000.0);
    assert_eq!(out.wb.tint, 150.0);
}

#[test]
fn delta_arithmetic_adds_back() {
    let (a, b) = (extract(&edited()), extract(&DevelopSettings::default()));
    let back = b + (a - b);
    assert!((back.exposure - a.exposure).abs() < 1e-9 && (back.mired - a.mired).abs() < 1e-9);
    assert!(((a - b) * 0.5).shadows.abs() < (a - b).shadows.abs());
}

#[test]
fn copy_style_keeps_light_and_crop() {
    let mut master = DevelopSettings::default();
    master.grain.amount = 30.0;
    master.curve.darks = -12.0;
    let mut target = DevelopSettings::default();
    target.light.exposure = 1.2;
    target.crop.flip_h = true;
    copy_style(&mut target, &master);
    assert_eq!((target.grain.amount, target.grain.size, target.grain.roughness), (master.grain.amount, master.grain.size, master.grain.roughness));
    assert_eq!(target.curve, master.curve);
    assert_eq!(target.light.exposure, 1.2);
    assert!(target.crop.flip_h);
}

#[test]
fn style_differences_names_changed_groups() {
    let a = DevelopSettings::default();
    let mut b = DevelopSettings::default();
    b.grain.amount = 15.0;
    b.light.exposure = 2.0; // not style
    assert_eq!(style_differences(&a, &b), vec!["grain"]);
}

#[test]
fn copy_style_keeps_the_targets_grain_seed() {
    let mut master = DevelopSettings::default();
    master.grain.seed = 7;
    let mut target = DevelopSettings::default();
    target.grain.seed = 99;
    copy_style(&mut target, &master);
    assert_eq!(target.grain.seed, 99);
}
