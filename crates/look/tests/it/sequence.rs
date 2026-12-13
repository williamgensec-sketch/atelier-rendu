use lightcraft_look::fingerprint::N;
use lightcraft_look::sequence::{SeqItem, harmonize, sequences};

fn item(id: u64, time: Option<&str>, gps: Option<(f64, f64)>, log_mean: f64) -> SeqItem {
    SeqItem { id, captured: time.map(str::to_string), gps, std_fp: [0.0; N], log_mean }
}

#[test]
fn photos_minutes_apart_split_into_sequences() {
    let items = [
        item(1, Some("2026-05-01T10:00:00"), None, 0.0),
        item(2, Some("2026-05-01T10:00:30"), None, 0.0),
        item(3, Some("2026-05-01T10:01:00"), None, 0.0),
        item(4, Some("2026-05-01T10:11:00"), None, 0.0),
    ];
    assert_eq!(sequences(&items), vec![vec![1, 2, 3], vec![4]]);
}

#[test]
fn sequences_follow_capture_order_not_input_order() {
    let items = [item(2, Some("2026-05-01T10:00:30"), None, 0.0), item(1, Some("2026-05-01T10:00:00"), None, 0.0)];
    assert_eq!(sequences(&items), vec![vec![1, 2]]);
}

#[test]
fn far_gps_splits_sequence() {
    let items = [
        item(1, Some("2026-05-01T10:00:00"), Some((48.8566, 2.3522)), 0.0),
        item(2, Some("2026-05-01T10:00:20"), Some((48.8600, 2.3522)), 0.0), // ~380 m north
    ];
    assert_eq!(sequences(&items).len(), 2);
}

#[test]
fn photo_without_time_is_alone() {
    let items = [item(1, Some("2026-05-01T10:00:00"), None, 0.0), item(2, None, None, 0.0), item(3, Some("2026-05-01T10:00:10"), None, 0.0)];
    let seqs = sequences(&items);
    assert!(seqs.contains(&vec![2]));
    assert!(seqs.contains(&vec![1, 3]));
}

#[test]
fn harmonize_pulls_outlier_toward_median_but_not_past_it() {
    let items = [
        item(1, Some("2026-05-01T10:00:00"), None, -2.0),
        item(2, Some("2026-05-01T10:00:10"), None, -2.1),
        item(3, Some("2026-05-01T10:00:20"), None, -1.9),
        item(4, Some("2026-05-01T10:00:30"), None, -1.2), // 0.8 EV brighter than the median
    ];
    let c = harmonize(&items, &sequences(&items));
    let k = c[&4];
    assert!(k < 0.0 && k.abs() <= 0.5 + 1e-12 && k.abs() < 0.8, "{k}");
    assert!(c[&1].abs() < k.abs() / 4.0, "photos near the median barely move");
}

#[test]
fn harmonize_leaves_scene_change_alone() {
    let mut items = vec![
        item(1, Some("2026-05-01T10:00:00"), None, -2.0),
        item(2, Some("2026-05-01T10:00:10"), None, -2.0),
        item(3, Some("2026-05-01T10:00:20"), None, -2.0),
        item(4, Some("2026-05-01T10:00:30"), None, 0.0),
    ];
    items[3].std_fp[6] = 5.0; // a different scene (indoors → outdoors)
    let c = harmonize(&items, &sequences(&items));
    assert_eq!(c[&4], 0.0);
}
