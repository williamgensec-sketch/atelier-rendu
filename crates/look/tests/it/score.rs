use lightcraft_look::score::{Reason, ScoreInput, review_keywords, score};

fn clean() -> ScoreInput {
    ScoreInput {
        final_exposure: 0.4,
        clipped: 0.001,
        auto_mired: 180.0,
        as_shot_mired: 185.0,
        sharpness: 0.02,
        seq_median_sharpness: Some(0.02),
        nearest: 1.0,
        far_threshold: 3.0,
        missing_exif: false,
        contrast_gap: Some(0.01),
    }
}

#[test]
fn clean_photo_scores_low_with_no_reasons() {
    let s = score(&clean());
    assert!(s.reasons.is_empty());
    assert!(s.value < 60);
}

#[test]
fn each_problem_adds_its_reason() {
    let cases = [
        (ScoreInput { final_exposure: -2.6, ..clean() }, Reason::BigCorrection),
        (ScoreInput { clipped: 0.05, ..clean() }, Reason::Clipped),
        (ScoreInput { as_shot_mired: 260.0, ..clean() }, Reason::MixedLight),
        (ScoreInput { sharpness: 0.002, ..clean() }, Reason::Blurry),
        (ScoreInput { nearest: 4.0, ..clean() }, Reason::FarFromReferences),
        (ScoreInput { missing_exif: true, ..clean() }, Reason::MissingExif),
        (ScoreInput { contrast_gap: Some(0.3), ..clean() }, Reason::ContrastFar),
    ];
    let base = score(&clean()).value;
    for (input, reason) in cases {
        let s = score(&input);
        assert_eq!(s.reasons, vec![reason], "{reason:?}");
        assert!(s.value > base);
        assert!(!reason.text().is_empty());
    }
}

#[test]
fn blur_needs_a_sequence_to_compare_with() {
    let s = score(&ScoreInput { sharpness: 0.002, seq_median_sharpness: None, ..clean() });
    assert!(!s.reasons.contains(&Reason::Blurry));
}

#[test]
fn score_is_capped_at_100() {
    let s = score(&ScoreInput {
        final_exposure: 4.0,
        clipped: 0.2,
        as_shot_mired: 400.0,
        sharpness: 0.0001,
        nearest: 9.0,
        missing_exif: true,
        ..clean()
    });
    assert_eq!(s.value, 100);
    assert_eq!(s.reasons.len(), 6);
}

#[test]
fn review_keywords_follow_bands() {
    assert!(review_keywords(59).is_empty());
    assert_eq!(review_keywords(60), vec!["Adaptive Look|Review".to_string(), "Adaptive Look|Review|60-79".to_string()]);
    assert_eq!(review_keywords(85), vec!["Adaptive Look|Review".to_string(), "Adaptive Look|Review|80-100".to_string()]);
}
