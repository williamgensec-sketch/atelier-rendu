//! `look.apply`: develop photos towards the learnt look, each with settings of its own.

use std::collections::HashMap;

use lightcraft_catalog::Op;
use lightcraft_develop::{DevelopSettings, controls};
use lightcraft_look::measure::RenderStats;
use lightcraft_look::params::{CHUNK, CLIP_MARGIN, CLIP_MAX_ITERS, CLIP_STEP_EV, CLIP_STEP_HIGHLIGHTS, REVIEW_THRESHOLD};
use lightcraft_look::profile::{Prediction, Profile};
use lightcraft_look::score::{ScoreInput, is_review_keyword, review_keywords_at, score};
use lightcraft_look::sequence::{SeqItem, harmonize, sequences};
use lightcraft_look::{apply as apply_adaptive, copy_style};
use serde_json::{Value, json};

use super::analyze::{Analysis, analyze, measure, normalized};
use super::store::{self, Entry, Run};
use super::{LABEL, is_protected};
use crate::cmd::bad;
use crate::{Result, Session};

const C: &str = "look.apply";

struct Work {
    a: Analysis,
    d: DevelopSettings,
    stats: RenderStats,
    pred: Prediction,
}

fn entry(status: &str, reason: Option<&str>) -> Entry {
    Entry { status: status.into(), reason: reason.map(str::to_string), ..Default::default() }
}

/// The photo's current settings with the predicted adaptive settings and the style, then the
/// highlight check: while the render clips more than the automatic settings did, darken a little.
fn develop(s: &Session, profile: &Profile, a: &Analysis, pred: &Prediction) -> (DevelopSettings, RenderStats) {
    let mut d = normalized(s.develop_of(a.id).as_deref().cloned().unwrap_or_default(), &a.info);
    apply_adaptive(&mut d, &(a.base_adaptive + pred.delta));
    copy_style(&mut d, &profile.style);
    let mut stats = measure(&a.src, &a.info, &d);
    for _ in 0..CLIP_MAX_ITERS {
        if stats.clipped <= a.base_render.clipped + CLIP_MARGIN {
            break;
        }
        let (e, h) = (d.light.exposure - CLIP_STEP_EV, d.light.highlights - CLIP_STEP_HIGHLIGHTS);
        controls::set(&mut d, "light.exposure", e);
        controls::set(&mut d, "light.highlights", h);
        stats = measure(&a.src, &a.info, &d);
    }
    (d, stats)
}

pub(crate) fn run(s: &mut Session, p: &Value) -> Result<Value> {
    let dir = store::dir(s, p, C)?;
    let profile: Profile = store::read_json(&dir.join(store::PROFILE))
        .map_err(|e| bad(C, e))?
        .ok_or_else(|| bad(C, "no Adaptive Look learnt yet: run look.learn first"))?;
    let force = p.get("force").and_then(Value::as_bool).unwrap_or(false);
    let threshold = match p.get("reviewThreshold") {
        None | Some(Value::Null) => REVIEW_THRESHOLD,
        Some(v) => v.as_u64().filter(|t| *t <= 100).map(|t| t as u8).ok_or_else(|| bad(C, "`reviewThreshold` must be 0–100"))?,
    };
    let pid = profile.id();
    let mut runlog: Run = store::read_json(&dir.join(store::RUN)).map_err(|e| bad(C, e))?.unwrap_or_default();
    if runlog.profile_id != pid {
        runlog = Run { profile_id: pid, ..Default::default() };
    }
    let targets = s.targets(p)?;
    if let Some(id) = targets.iter().find(|id| s.catalog.photo(**id).is_none()) {
        return Err(bad(C, format!("no such photo: {}", id.0)));
    }
    let refs: Vec<u64> = profile.references.iter().map(|r| r.id).collect();
    let (mut skipped, mut pending, mut work) = (Vec::new(), Vec::new(), Vec::new());
    // pass 1: analyse and predict, nothing written
    for id in targets {
        let key = id.0.to_string();
        let reason = if refs.contains(&id.0) {
            Some("reference")
        } else if !force && runlog.photos.get(&key).is_some_and(|e| e.status == "done") {
            Some("done")
        } else if force {
            None
        } else {
            s.catalog.photo(id).and_then(|ph| is_protected(ph))
        };
        if let Some(reason) = reason {
            skipped.push(json!({"id": id.0, "reason": reason}));
            if reason != "done" {
                runlog.photos.insert(key, entry("skipped", Some(reason)));
            }
            continue;
        }
        match analyze(s, id) {
            Err(e) => {
                pending.push(id.0);
                runlog.photos.insert(key, entry("pending", Some(&e)));
            }
            Ok(a) => {
                let pred = profile.predict(&a.fingerprint);
                let (d, stats) = develop(s, &profile, &a, &pred);
                work.push(Work { a, d, stats, pred });
            }
        }
    }
    // pass 2: sequences, harmonizing, score
    let items: Vec<SeqItem> = work
        .iter()
        .map(|w| {
            let photo = s.catalog.photo(w.a.id);
            SeqItem {
                id: w.a.id.0,
                captured: photo.and_then(|ph| ph.captured.clone()),
                gps: photo.and_then(|ph| ph.meta.gps),
                std_fp: profile.standardize(&w.a.fingerprint),
                log_mean: w.stats.log_mean,
            }
        })
        .collect();
    let seqs = sequences(&items);
    let corrections = harmonize(&items, &seqs);
    for w in &mut work {
        let k = corrections.get(&w.a.id.0).copied().unwrap_or(0.0);
        if k != 0.0 {
            let e = w.d.light.exposure + k;
            controls::set(&mut w.d, "light.exposure", e);
            w.stats = measure(&w.a.src, &w.a.info, &w.d);
        }
    }
    let sharp: HashMap<u64, f64> = work.iter().map(|w| (w.a.id.0, w.stats.sharpness)).collect();
    let mut seq_of: HashMap<u64, (usize, Option<f64>)> = HashMap::new();
    for (n, seq) in seqs.iter().enumerate() {
        let median = (seq.len() >= 3).then(|| {
            let mut v: Vec<f64> = seq.iter().filter_map(|id| sharp.get(id).copied()).collect();
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        });
        for id in seq {
            seq_of.insert(*id, (n, median));
        }
    }
    let far = profile.far_threshold();
    // pass 3: write, a history step per chunk, recording each chunk
    let (mut processed, mut review) = (0usize, 0usize);
    for chunk in work.chunks(CHUNK) {
        let mut ops = Vec::new();
        let mut done = Vec::new();
        for w in chunk {
            let (seq, median) = seq_of.get(&w.a.id.0).copied().unwrap_or((0, None));
            let sc = score(&ScoreInput {
                final_exposure: w.d.light.exposure,
                clipped: w.stats.clipped,
                auto_mired: w.a.auto_mired,
                as_shot_mired: w.a.as_shot_mired,
                sharpness: w.stats.sharpness,
                seq_median_sharpness: median,
                nearest: w.pred.nearest,
                far_threshold: far,
                missing_exif: w.a.fingerprint.missing_exif,
            });
            ops.extend(s.develop_op(w.a.id, w.d.clone(), LABEL));
            if let Some(photo) = s.catalog.photo(w.a.id) {
                let mut meta = photo.meta.clone();
                meta.keywords.retain(|k| !is_review_keyword(k));
                let add = review_keywords_at(sc.value, threshold);
                if !add.is_empty() {
                    review += 1;
                }
                meta.keywords.extend(add);
                if meta != photo.meta {
                    ops.push(Op::SetMeta { id: w.a.id, meta: Box::new(meta) });
                }
            }
            done.push((
                w.a.id,
                Entry { status: "done".into(), score: Some(sc.value), reasons: Some(sc.reasons), sequence: Some(seq), ..Default::default() },
            ));
        }
        if !ops.is_empty() {
            s.commit(LABEL, Op::Batch { ops })?;
        }
        processed += done.len();
        for (id, e) in done {
            runlog.photos.insert(id.0.to_string(), e);
        }
        store::write_json(&dir.join(store::RUN), &runlog).map_err(|e| bad(C, e))?;
    }
    store::write_json(&dir.join(store::RUN), &runlog).map_err(|e| bad(C, e))?;
    Ok(json!({"processed": processed, "pending": pending, "skipped": skipped, "review": review}))
}
