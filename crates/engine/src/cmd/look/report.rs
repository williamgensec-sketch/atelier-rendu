//! `look.status` and `look.validate`: what the runs did, and how close the predictions come to the
//! person's own edits.

use std::path::Path;

use lightcraft_catalog::PhotoId;
use lightcraft_look::apply as apply_adaptive;
use lightcraft_look::measure::{mean_delta_e, render_stats};
use serde_json::{Value, json};

use super::analyze::{analyze, match_contrast, normalized, render_image};
use super::store::{self, Run};
use super::{build_profile, id_list, user_adaptive};
use crate::cmd::bad;
use crate::{Result, Session};

fn csv_field(v: &str) -> String {
    if v.contains([',', '"', '\n']) { format!("\"{}\"", v.replace('"', "\"\"")) } else { v.to_string() }
}

fn write_csv(path: &Path, header: &[&str], rows: &[Vec<String>]) -> std::result::Result<(), String> {
    let mut out = header.join(",");
    out.push('\n');
    for r in rows {
        out.push_str(&r.iter().map(|f| csv_field(f)).collect::<Vec<_>>().join(","));
        out.push('\n');
    }
    std::fs::write(path, out).map_err(|e| format!("{}: {e}", path.display()))
}

pub(crate) fn status(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "look.status";
    let dir = store::dir(s, p, C)?;
    let run: Run =
        store::read_json(&dir.join(store::RUN)).map_err(|e| bad(C, e))?.ok_or_else(|| bad(C, "no Adaptive Look run yet: run look.apply first"))?;
    let count = |st: &str| run.photos.values().filter(|e| e.status == st).count();
    let mut photos: Vec<(u64, &super::store::Entry)> =
        run.photos.iter().filter(|(_, e)| e.status == "done").filter_map(|(k, e)| k.parse::<u64>().ok().map(|id| (id, e))).collect();
    photos.sort_by(|a, b| b.1.score.cmp(&a.1.score).then(a.0.cmp(&b.0)));
    let file = |id: u64| s.catalog.photo(PhotoId(id)).map(|ph| ph.file_name.clone()).unwrap_or_default();
    let mut rows = Vec::new();
    let mut list = Vec::new();
    for (id, e) in &photos {
        let reasons = e.reasons.clone().unwrap_or_default();
        rows.push(vec![
            id.to_string(),
            file(*id),
            e.score.unwrap_or(0).to_string(),
            reasons.iter().map(|r| r.text()).collect::<Vec<_>>().join("; "),
            e.sequence.map(|q| q.to_string()).unwrap_or_default(),
        ]);
        list.push(json!({"id": id, "file": file(*id), "score": e.score, "reasons": reasons, "sequence": e.sequence}));
    }
    write_csv(&dir.join("status.csv"), &["id", "file", "score", "reasons", "sequence"], &rows).map_err(|e| bad(C, e))?;
    let review = photos
        .iter()
        .filter(|(id, _)| {
            s.catalog.photo(PhotoId(*id)).is_some_and(|ph| ph.meta.keywords.iter().any(|k| lightcraft_look::score::is_review_keyword(k)))
        })
        .count();
    Ok(json!({
        "profileId": run.profile_id,
        "done": photos.len(),
        "pending": count("pending"),
        "skipped": count("skipped"),
        "review": review,
        "photos": list,
    }))
}

fn timestamp() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    chrono::DateTime::from_timestamp(secs, 0).map(|t| t.format("%Y%m%d-%H%M%S").to_string()).unwrap_or_else(|| "unknown".into())
}

pub(crate) fn validate(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "look.validate";
    let refs = id_list(p, "refs", C)?;
    let holdout = id_list(p, "holdout", C)?;
    if holdout.is_empty() {
        return Err(bad(C, "`holdout` names no photos"));
    }
    if let Some(id) = holdout.iter().find(|id| refs.contains(id)) {
        return Err(bad(C, format!("photo {} is both a reference and held out", id.0)));
    }
    let dir = store::dir(s, p, C)?;
    let master = refs.first().copied().unwrap_or(PhotoId(0));
    let (profile, _, _) = build_profile(s, &refs, master, C)?;
    let (mut photos, mut rows, mut offline) = (Vec::new(), Vec::new(), Vec::new());
    let (mut sum_de, mut sum_gap, mut sum_de_plain) = (0.0, 0.0, 0.0);
    for &id in &holdout {
        if s.catalog.photo(id).is_none() {
            return Err(bad(C, format!("no such photo: {}", id.0)));
        }
        let Ok(a) = analyze(s, id) else {
            offline.push(id.0);
            continue;
        };
        let user = normalized(s.develop_of(id).as_deref().cloned().unwrap_or_default(), &a.info);
        let pred = profile.predict(&a.fingerprint);
        let mut predicted = user.clone();
        apply_adaptive(&mut predicted, &(a.base_adaptive + pred.delta));
        let ui = render_image(&a.src, &a.info, &user);
        // the same prediction without the contrast and depth fit, to tell what the fit gains
        let de_plain = mean_delta_e(&ui, &render_image(&a.src, &a.info, &predicted)).unwrap_or(0.0);
        if let Some(c) = &pred.contrast {
            match_contrast(&a, &mut predicted, &c.for_photo(&a.base_contrast.signature));
        }
        let pi = render_image(&a.src, &a.info, &predicted);
        let de = mean_delta_e(&ui, &pi).unwrap_or(0.0);
        let gap = render_stats(&pi).log_mean - render_stats(&ui).log_mean;
        let d = user_adaptive(&predicted, &a.info) - user_adaptive(&user, &a.info);
        sum_de += de;
        sum_de_plain += de_plain;
        sum_gap += gap.abs();
        rows.push(vec![
            id.0.to_string(),
            format!("{de:.3}"),
            format!("{de_plain:.3}"),
            format!("{gap:.3}"),
            format!("{:.3}", d.exposure),
            format!("{:.1}", d.mired),
        ]);
        photos.push(json!({"id": id.0, "deltaE": de, "deltaEWithoutContrastFit": de_plain, "exposureGapEv": gap, "sliders": d}));
    }
    if photos.is_empty() {
        return Err(bad(C, format!("no held-out photo could be read: {offline:?}")));
    }
    let n = photos.len() as f64;
    let path = dir.join(format!("validation-{}.csv", timestamp()));
    write_csv(&path, &["id", "deltaE", "deltaEWithoutContrastFit", "exposureGapEv", "exposureSliderGap", "miredGap"], &rows)
        .map_err(|e| bad(C, e))?;
    Ok(
        json!({"meanDeltaE": sum_de / n, "meanDeltaEWithoutContrastFit": sum_de_plain / n, "meanExposureGapEv": sum_gap / n, "photos": photos, "offline": offline, "csv": path.to_string_lossy()}),
    )
}
