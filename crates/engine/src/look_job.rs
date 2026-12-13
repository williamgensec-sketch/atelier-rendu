//! The Adaptive Look's apply run, split so it can leave the UI thread: [`prepare`] reads what it
//! needs from the [`Session`], [`ApplyJob::run`] decodes, measures and predicts without it (on a
//! worker thread in the app, inline in `look.apply`), and [`apply_chunk`] writes each finished chunk
//! back, one history step at a time. A photo the person changed in between is left alone.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use lightcraft_catalog::{Op, Photo, PhotoId};
use lightcraft_develop::{DevelopSettings, controls};
use lightcraft_look::fingerprint::Fingerprint;
use lightcraft_look::measure::RenderStats;
use lightcraft_look::params::{CHUNK, CLIP_MARGIN, CLIP_MAX_ITERS, CLIP_STEP_EV, CLIP_STEP_HIGHLIGHTS, REVIEW_THRESHOLD};
use lightcraft_look::profile::{Prediction, Profile};
use lightcraft_look::score::{ScoreInput, is_review_keyword, review_keywords_at, score};
use lightcraft_look::sequence::{SeqItem, harmonize, sequences};
use lightcraft_look::tones;
use lightcraft_look::{apply as apply_adaptive, copy_style};
use lightcraft_pipeline::SourceInfo;
use rayon::prelude::*;
use serde_json::{Value, json};

use crate::cmd::bad;
use crate::cmd::look::analyze::{Analysis, BATCH, analyze_loaded, contrast_of, match_contrast, measure, normalized};
use crate::cmd::look::store::{self, Entry, Run};
use crate::cmd::look::{LABEL, is_done, is_protected};
use crate::media::{SourceLevel, SourceRef};
use crate::{Result, Session};

const C: &str = "look.apply";

/// The smart album of the photos to check, created the first time a run flags one.
pub const REVIEW_ALBUM: &str = "Adaptive Look – Review";

/// Creates [`REVIEW_ALBUM`] unless an album of that name exists.
fn ensure_review_album(s: &mut Session) -> Result<()> {
    if s.catalog.albums().any(|a| a.name == REVIEW_ALBUM) {
        return Ok(());
    }
    let rules = json!({"ruleSet": {"match": "all", "rules": [{"field": "keywords", "op": "is", "value": lightcraft_look::score::REVIEW_KEYWORD}]}});
    s.execute("album.createSmart", &json!({"name": REVIEW_ALBUM, "rules": rules}))?;
    Ok(())
}

/// One photo to develop, as it was when the run was prepared.
struct Target {
    photo: Arc<Photo>,
    before: Arc<DevelopSettings>,
    source: SourceRef,
    info: SourceInfo,
}

/// What pass 1 keeps of a photo: measures and settings, not its preview (5,000 previews would not
/// fit in memory; the few a chunk needs again are decoded again).
struct Work {
    target: Target,
    fingerprint: Fingerprint,
    auto_mired: f64,
    as_shot_mired: f64,
    d: DevelopSettings,
    stats: RenderStats,
    /// The contrast target and the render's contrast measures, when the profile has a target.
    contrast: Option<(tones::Signature, tones::Measure)>,
    pred: Prediction,
}

/// An apply run, ready to go off the UI thread.
pub struct ApplyJob {
    profile: Profile,
    threshold: u8,
    targets: Vec<Target>,
    /// Photos per history step (and per [`Chunk`]).
    pub chunk: usize,
}

/// What [`apply_chunk`] needs to know about the run.
pub struct Prepared {
    library: u64,
    dir: PathBuf,
    skipped: Vec<(u64, String)>,
}

impl Prepared {
    /// Photos left alone, each with why: `reference`, `edited` or `done`.
    pub fn skipped(&self) -> &[(u64, String)] {
        &self.skipped
    }

    /// The library generation the run was prepared in ([`Session::library_generation`]).
    pub fn library(&self) -> u64 {
        self.library
    }
}

/// A finished chunk: the settings and review keywords of its photos, and the photos that could not
/// be read.
pub struct Chunk {
    photos: Vec<ChunkPhoto>,
    pending: Vec<(PhotoId, String)>,
}

struct ChunkPhoto {
    id: PhotoId,
    before: Arc<DevelopSettings>,
    settings: DevelopSettings,
    entry: Entry,
    keywords: Vec<String>,
}

/// What a chunk did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChunkOutcome {
    pub processed: usize,
    pub review: usize,
    pub pending: Vec<u64>,
    /// Photos the person changed during the run, left as they are.
    pub changed: Vec<u64>,
}

fn entry(status: &str, reason: Option<&str>) -> Entry {
    Entry { status: status.into(), reason: reason.map(str::to_string), ..Default::default() }
}

/// Reads the profile, the targets (`ids` or the selection) and what to leave alone; records the
/// photos left alone in `run.json`. Changes no photo.
pub fn prepare(s: &mut Session, p: &Value) -> Result<(ApplyJob, Prepared)> {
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
    let ids = s.targets(p)?;
    if let Some(id) = ids.iter().find(|id| s.catalog.photo(**id).is_none()) {
        return Err(bad(C, format!("no such photo: {}", id.0)));
    }
    let refs: Vec<u64> = profile.references.iter().map(|r| r.id).collect();
    let (mut skipped, mut targets) = (Vec::new(), Vec::new());
    for id in ids {
        let Some(photo) = s.catalog.photo(id).cloned() else { continue };
        let key = id.0.to_string();
        let reason = if refs.contains(&id.0) || photo.copy_of.is_some_and(|m| refs.contains(&m.0)) {
            Some("reference")
        } else if !force && runlog.photos.get(&key).is_some_and(|e| e.status == "done") && is_done(&photo) {
            Some("done")
        } else if force {
            None
        } else {
            is_protected(&photo)
        };
        if let Some(reason) = reason {
            skipped.push((id.0, reason.to_string()));
            if reason != "done" {
                runlog.photos.insert(key, entry("skipped", Some(reason)));
            }
            continue;
        }
        let before = s.develop_of(id).unwrap_or_default();
        // uncached: a cached decoded source in each of 5,000 targets would not fit in memory
        let source = s.media.source_ref_uncached(&photo, SourceLevel::Thumb);
        let info = s.source_info(id);
        targets.push(Target { photo: Arc::new((*photo).clone()), before, source, info });
    }
    store::write_json(&dir.join(store::RUN), &runlog).map_err(|e| bad(C, e))?;
    let chunk = match p.get("chunk") {
        None | Some(Value::Null) => CHUNK,
        Some(v) => v.as_u64().filter(|n| *n > 0).map(|n| n as usize).ok_or_else(|| bad(C, "`chunk` must be a positive number of photos"))?,
    };
    Ok((ApplyJob { profile, threshold, targets, chunk }, Prepared { library: s.library_generation(), dir, skipped }))
}

/// The photo's settings as read with the predicted adaptive settings and the style, then the
/// contrast and depth of the closest references ([`match_contrast`]), then the highlight check:
/// while the render clips more than the automatic settings did, darken a little.
fn develop(
    profile: &Profile,
    before: &DevelopSettings,
    a: &Analysis,
    pred: &Prediction,
) -> (DevelopSettings, RenderStats, Option<(tones::Signature, tones::Measure)>) {
    let mut d = normalized(before.clone(), &a.info);
    apply_adaptive(&mut d, &(a.base_adaptive + pred.delta));
    copy_style(&mut d, &profile.style);
    let (mut stats, mut contrast) = match &pred.contrast {
        Some(c) => {
            let target = c.for_photo(&a.base_contrast.signature);
            let (st, m) = match_contrast(a, &mut d, &target);
            (st, Some((target, m)))
        }
        None => (measure(&a.src, &a.info, &d), None),
    };
    let mut darkened = false;
    for _ in 0..CLIP_MAX_ITERS {
        if stats.clipped <= a.base_render.clipped + CLIP_MARGIN {
            break;
        }
        let (e, h) = (d.light.exposure - CLIP_STEP_EV, d.light.highlights - CLIP_STEP_HIGHLIGHTS);
        controls::set(&mut d, "light.exposure", e);
        controls::set(&mut d, "light.highlights", h);
        stats = measure(&a.src, &a.info, &d);
        darkened = true;
    }
    if let Some((_, m)) = contrast.as_mut().filter(|_| darkened) {
        *m = contrast_of(&a.src, &a.info, &d);
    }
    (d, stats, contrast)
}

fn load(t: &Target) -> std::result::Result<(Arc<lightcraft_raster::Rgb32f>, SourceInfo), String> {
    let decoded = t.source.load_source()?;
    let info = decoded.info_or(t.info.clone());
    Ok((decoded.image.clone(), info))
}

impl ApplyJob {
    /// Photos the run will try to develop.
    pub fn len(&self) -> usize {
        self.targets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.targets.is_empty()
    }

    /// Analyses every photo, harmonizes sequences, scores, and hands each finished chunk to `emit`.
    /// `progress(done, total)` counts analysed photos. Stops between batches once `cancel` is set;
    /// chunks already emitted stand. Needs no [`Session`].
    pub fn run(self, cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64), emit: &mut dyn FnMut(Chunk)) {
        let ApplyJob { profile, threshold, targets, chunk } = self;
        let total = targets.len() as u64;
        let (mut work, mut pending, mut done) = (Vec::new(), Vec::new(), 0u64);
        let mut targets = targets.into_iter();
        // pass 1: analyse and predict
        loop {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            let batch: Vec<Target> = targets.by_ref().take(BATCH).collect();
            if batch.is_empty() {
                break;
            }
            let analysed: Vec<(Target, std::result::Result<Analysis, String>)> = batch
                .into_par_iter()
                .map(|t| {
                    let a = load(&t).and_then(|(src, info)| analyze_loaded(&t.photo, src, info));
                    (t, a)
                })
                .collect();
            for (t, a) in analysed {
                match a {
                    Err(e) => pending.push((t.photo.id, e)),
                    Ok(a) => {
                        let pred = profile.predict(&a.fingerprint);
                        let (d, stats, contrast) = develop(&profile, &t.before, &a, &pred);
                        let Analysis { fingerprint, auto_mired, as_shot_mired, .. } = a;
                        work.push(Work { target: t, fingerprint, auto_mired, as_shot_mired, d, stats, contrast, pred });
                    }
                }
                done += 1;
            }
            progress(done, total);
        }
        if !pending.is_empty() {
            emit(Chunk { photos: Vec::new(), pending });
        }
        // pass 2: sequences and harmonizing
        let items: Vec<SeqItem> = work
            .iter()
            .map(|w| SeqItem {
                id: w.target.photo.id.0,
                captured: w.target.photo.captured.clone(),
                gps: w.target.photo.meta.gps,
                std_fp: profile.standardize(&w.fingerprint),
                log_mean: w.stats.log_mean,
            })
            .collect();
        let seqs = sequences(&items);
        let corrections = harmonize(&items, &seqs);
        // sharpness barely depends on exposure: the sequence medians use the measures before harmonizing
        let sharp: HashMap<u64, f64> = work.iter().map(|w| (w.target.photo.id.0, w.stats.sharpness)).collect();
        let mut seq_of: HashMap<u64, (usize, Option<f64>)> = HashMap::new();
        for (n, seq) in seqs.iter().enumerate() {
            let median = (seq.len() >= 3).then(|| {
                let mut v: Vec<f64> = seq.iter().filter_map(|id| sharp.get(id).copied()).collect();
                v.sort_by(f64::total_cmp);
                v.get(v.len() / 2).copied()
            });
            for id in seq {
                seq_of.insert(*id, (n, median.flatten()));
            }
        }
        let far = profile.far_threshold();
        // pass 3: one chunk per history step
        for part in work.chunks_mut(chunk.max(1)) {
            if cancel.load(Ordering::Relaxed) {
                return;
            }
            harmonize_part(part, &corrections);
            let photos = part
                .iter()
                .map(|w| {
                    let id = w.target.photo.id;
                    let (seq, median) = seq_of.get(&id.0).copied().unwrap_or((0, None));
                    let sc = score(&ScoreInput {
                        final_exposure: w.d.light.exposure,
                        clipped: w.stats.clipped,
                        auto_mired: w.auto_mired,
                        as_shot_mired: w.as_shot_mired,
                        sharpness: w.stats.sharpness,
                        seq_median_sharpness: median,
                        nearest: w.pred.nearest,
                        far_threshold: far,
                        missing_exif: w.fingerprint.missing_exif,
                        contrast_gap: w.contrast.as_ref().map(|(t, m)| tones::gap(&m.signature, t)),
                    });
                    ChunkPhoto {
                        id,
                        before: w.target.before.clone(),
                        settings: w.d.clone(),
                        keywords: review_keywords_at(sc.value, threshold),
                        entry: Entry {
                            status: "done".into(),
                            score: Some(sc.value),
                            reasons: Some(sc.reasons),
                            sequence: Some(seq),
                            ..Default::default()
                        },
                    }
                })
                .collect();
            emit(Chunk { photos, pending: Vec::new() });
        }
    }
}

/// Adds each photo's sequence correction and measures it again, its preview decoded again (a
/// photo whose preview is gone since keeps the measures from before).
fn harmonize_part(part: &mut [Work], corrections: &HashMap<u64, f64>) {
    part.par_iter_mut().for_each(|w| {
        let Some(k) = corrections.get(&w.target.photo.id.0).copied().filter(|k| *k != 0.0) else { return };
        let e = w.d.light.exposure + k;
        controls::set(&mut w.d, "light.exposure", e);
        if let Ok((src, info)) = load(&w.target) {
            w.stats = measure(&src, &info, &w.d);
            if let Some((_, m)) = &mut w.contrast {
                *m = contrast_of(&src, &info, &w.d);
            }
        }
    });
}

/// Writes a finished chunk: one history step for its photos (each photo the person changed since
/// [`prepare`] is left alone), saved to disk before `run.json` records it. Refuses a chunk prepared
/// in another library.
pub fn apply_chunk(s: &mut Session, prep: &Prepared, chunk: Chunk) -> Result<ChunkOutcome> {
    if s.library_generation() != prep.library {
        return Err(bad(C, "another library was opened: the Adaptive Look run stopped"));
    }
    let path = prep.dir.join(store::RUN);
    let mut runlog: Run = store::read_json(&path).map_err(|e| bad(C, e))?.unwrap_or_default();
    let mut out = ChunkOutcome::default();
    for (id, e) in chunk.pending {
        out.pending.push(id.0);
        runlog.photos.insert(id.0.to_string(), entry("pending", Some(&e)));
    }
    let mut ops = Vec::new();
    for ph in chunk.photos {
        let Some(photo) = s.catalog.photo(ph.id) else { continue };
        if s.develop_of(ph.id).is_none_or(|now| now != ph.before) {
            out.changed.push(ph.id.0);
            runlog.photos.insert(ph.id.0.to_string(), entry("skipped", Some("changed")));
            continue;
        }
        // the keywords as they are now (the person may have changed them), less the old review ones
        let mut meta = photo.meta.clone();
        meta.keywords.retain(|k| !is_review_keyword(k));
        if !ph.keywords.is_empty() {
            out.review += 1;
        }
        meta.keywords.extend(ph.keywords);
        if meta != photo.meta {
            ops.push(Op::SetMeta { id: ph.id, meta: Box::new(meta) });
        }
        ops.extend(s.develop_op(ph.id, ph.settings, LABEL));
        runlog.photos.insert(ph.id.0.to_string(), ph.entry);
        out.processed += 1;
    }
    if !ops.is_empty() {
        s.commit(LABEL, Op::Batch { ops })?;
        // on disk before run.json says "done": a crash or unplugged drive loses neither
        s.persist()?;
    }
    store::write_json(&path, &runlog).map_err(|e| bad(C, e))?;
    if out.review > 0 {
        ensure_review_album(s)?;
    }
    Ok(out)
}

/// `look.apply` inline: the whole run on this thread.
pub(crate) fn run_inline(s: &mut Session, p: &Value) -> Result<Value> {
    let (job, prep) = prepare(s, p)?;
    let mut total = ChunkOutcome::default();
    let mut failed = None;
    job.run(&AtomicBool::new(false), &mut |_, _| {}, &mut |chunk| {
        if failed.is_some() {
            return;
        }
        match apply_chunk(s, &prep, chunk) {
            Ok(o) => {
                total.processed += o.processed;
                total.review += o.review;
                total.pending.extend(o.pending);
                total.changed.extend(o.changed);
            }
            Err(e) => failed = Some(e),
        }
    });
    if let Some(e) = failed {
        return Err(e);
    }
    let mut skipped: Vec<Value> = prep.skipped.iter().map(|(id, r)| json!({"id": id, "reason": r})).collect();
    skipped.extend(total.changed.iter().map(|id| json!({"id": id, "reason": "changed"})));
    Ok(json!({"processed": total.processed, "pending": total.pending, "skipped": skipped, "review": total.review}))
}
