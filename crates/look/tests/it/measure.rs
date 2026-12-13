use lightcraft_look::measure::{delta_e_2000, mean_delta_e, render_stats, scene_stats, srgb8_to_lab};
use lightcraft_raster::{Image, Rgb32f, Rgba8};

fn flat_linear(v: f32) -> Rgb32f {
    Image { width: 16, height: 16, data: vec![[v; 3]; 256] }
}

fn checker(w: usize) -> Rgba8 {
    let data = (0..w * w).map(|i| if ((i % w) / 2 + (i / w) / 2).is_multiple_of(2) { [230, 230, 230, 255] } else { [20, 20, 20, 255] }).collect();
    Image { width: w, height: w, data }
}

fn box_blur(img: &Rgba8) -> Rgba8 {
    let (w, h) = (img.width, img.height);
    let mut out = img.clone();
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 3];
            let mut n = 0;
            for dy in -2i64..=2 {
                for dx in -2i64..=2 {
                    let (xx, yy) = (x as i64 + dx, y as i64 + dy);
                    if xx >= 0 && yy >= 0 && (xx as usize) < w && (yy as usize) < h {
                        let p = img.data[yy as usize * w + xx as usize];
                        for c in 0..3 {
                            sum[c] += p[c] as u32;
                        }
                        n += 1;
                    }
                }
            }
            out.data[y * w + x] = [(sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8, 255];
        }
    }
    out
}

#[test]
fn delta_e_2000_matches_reference_pair() {
    // pair 1 of the CIEDE2000 test data published by Sharma, Wu and Dalal (2005)
    let d = delta_e_2000([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485]);
    assert!((d - 2.0425).abs() < 1e-4, "{d}");
}

#[test]
fn identical_renders_have_zero_delta_e() {
    let a = checker(8);
    assert_eq!(mean_delta_e(&a, &a), Some(0.0));
    assert_eq!(mean_delta_e(&a, &checker(4)), None);
}

#[test]
fn white_converts_to_lightness_100() {
    let lab = srgb8_to_lab([255, 255, 255]);
    assert!((lab[0] - 100.0).abs() < 0.1 && lab[1].abs() < 0.5 && lab[2].abs() < 0.5, "{lab:?}");
}

#[test]
fn brighter_image_has_higher_log_mean() {
    assert!(scene_stats(&flat_linear(0.4)).log_mean_ev > scene_stats(&flat_linear(0.1)).log_mean_ev);
    let px = |v: u8| Image { width: 4, height: 4, data: vec![[v, v, v, 255]; 16] };
    assert!(render_stats(&px(200)).log_mean > render_stats(&px(60)).log_mean);
}

#[test]
fn blown_image_reports_more_clipping() {
    assert!(scene_stats(&flat_linear(1.5)).clipped > scene_stats(&flat_linear(0.3)).clipped);
    let px = |v: u8| Image { width: 4, height: 4, data: vec![[v, v, v, 255]; 16] };
    assert!(render_stats(&px(255)).clipped > render_stats(&px(128)).clipped);
}

#[test]
fn blurred_image_is_less_sharp() {
    let sharp = checker(32);
    assert!(render_stats(&box_blur(&sharp)).sharpness < render_stats(&sharp).sharpness);
}

#[test]
fn wide_scene_has_wider_range() {
    let mut img = flat_linear(0.2);
    for (i, p) in img.data.iter_mut().enumerate() {
        if i.is_multiple_of(2) {
            *p = [0.002; 3];
        }
    }
    assert!(scene_stats(&img).range_ev > scene_stats(&flat_linear(0.2)).range_ev);
}
