//! Adaptive Look commands (`look.*`) on the demo library.
use std::path::{Path, PathBuf};

use lightcraft_catalog::{HistoryStep, PhotoId};
use serde_json::{Value, json};

use crate::Session;

fn store(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("lc-look-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

/// The demo library with its first `n` photos developed by hand: exposure +0.3 over default and
/// grain on the first (the master).
fn with_refs(n: usize) -> (Session, Vec<u64>) {
    let mut s = Session::with_demo();
    let ids: Vec<u64> = s.visible().iter().take(n).map(|id| id.0).collect();
    for (i, id) in ids.iter().enumerate() {
        s.execute("develop.set", &json!({"ids": [id], "control": "light.exposure", "value": 0.3})).unwrap();
        if i == 0 {
            s.execute("develop.set", &json!({"ids": [id], "control": "grain.amount", "value": 25})).unwrap();
        }
    }
    (s, ids)
}

fn learn(s: &mut Session, refs: &[u64], dir: &Path) -> crate::Result<Value> {
    s.execute("look.learn", &json!({"refs": refs, "store": dir}))
}

#[test]
fn learn_writes_profile_with_one_reference_per_ref() {
    let (mut s, ids) = with_refs(4);
    let dir = store("learn");
    let r = learn(&mut s, &ids, &dir).unwrap();
    assert_eq!(r["references"], 4);
    let profile: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("profile.json")).unwrap()).unwrap();
    assert_eq!(profile["references"].as_array().unwrap().len(), 4);
    assert_eq!(profile["master"], ids[0]);
    assert!(profile["style"]["grain"]["amount"].as_f64().unwrap() > 0.0);
}

#[test]
fn learn_refuses_fewer_than_three_references() {
    let (mut s, ids) = with_refs(2);
    let dir = store("few");
    assert!(learn(&mut s, &ids, &dir).is_err());
    assert!(!dir.join("profile.json").exists());
}

#[test]
fn learn_warns_when_reference_styles_differ() {
    let (mut s, ids) = with_refs(3);
    let dir = store("styles");
    let r = learn(&mut s, &ids, &dir).unwrap();
    let warnings = r["styleWarnings"].as_array().unwrap();
    assert!(!warnings.is_empty(), "the master has grain, the others none");
    assert!(warnings[0]["fields"].as_array().unwrap().iter().any(|f| f == "grain"));
}

#[test]
fn learn_without_disk_library_or_store_is_refused() {
    let (mut s, ids) = with_refs(3);
    let e = s.execute("look.learn", &json!({"refs": ids})).unwrap_err().to_string();
    assert!(e.contains("store"), "{e}");
}

#[test]
fn is_protected_ignores_import_and_adaptive_steps() {
    let mut s = Session::with_demo();
    let id = s.visible()[0];
    let mut p = (**s.catalog.photo(id).unwrap()).clone();
    let d = p.develop.clone();
    let step = |label: &str| HistoryStep { label: label.into(), settings: d.clone() };
    p.history = vec![step("Import adjustments"), step("Adaptive Look")];
    assert_eq!(crate::cmd::look_is_protected(&p), None);
    p.history.push(step("Exposure"));
    assert_eq!(crate::cmd::look_is_protected(&p), Some("edited"));
}

// ---- look.apply ----

fn run_json(dir: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(dir.join("run.json")).unwrap()).unwrap()
}

fn status_of(run: &Value, id: u64) -> String {
    run["photos"][id.to_string()]["status"].as_str().unwrap_or("").to_string()
}

/// A library on disk at `dir` holding one plain JPEG (no capture data) at `dir/in/Plain.jpg`.
fn session_with_jpeg(dir: &Path) -> (Session, u64, PathBuf) {
    let src = dir.join("in");
    std::fs::create_dir_all(&src).unwrap();
    let jpg = src.join("Plain.jpg");
    let img = lightcraft_raster::Rgba8::from_fn(64, 48, |x, y| [(x * 3 + 40) as u8, (y * 4 + 30) as u8, 90, 255]);
    let bytes = lightcraft_codecs::encode_jpeg(&lightcraft_codecs::EncodeImage::rgba8(&img), 90, Default::default(), &Default::default()).unwrap();
    std::fs::write(&jpg, bytes).unwrap();
    let mut s = Session::new().with_fs();
    s.execute("library.import", &json!({"paths": [jpg.to_string_lossy()]})).unwrap();
    let id = s.catalog.photos().find(|p| p.file_name == "Plain.jpg").unwrap().id.0;
    (s, id, jpg)
}

fn others(s: &mut Session, refs: &[u64]) -> Vec<u64> {
    s.visible().iter().map(|id| id.0).filter(|id| !refs.contains(id)).collect()
}

#[test]
fn apply_gives_different_settings_to_differently_exposed_photos() {
    let (mut s, refs) = with_refs(4);
    let dir = store("apply-diff");
    learn(&mut s, &refs, &dir).unwrap();
    let targets = others(&mut s, &refs);
    let r = s.execute("look.apply", &json!({"ids": targets, "store": dir})).unwrap();
    // the demo's pre-edited photos (settings changed, no history step) are left alone
    let edited: Vec<u64> = r["skipped"].as_array().unwrap().iter().map(|k| k["id"].as_u64().unwrap()).collect();
    assert!(r["skipped"].as_array().unwrap().iter().all(|k| k["reason"] == "edited"), "{r}");
    let targets: Vec<u64> = targets.into_iter().filter(|id| !edited.contains(id)).collect();
    assert_eq!(r["processed"].as_u64().unwrap() as usize, targets.len());
    let mut exposures: Vec<f64> = targets.iter().map(|id| s.develop_of(PhotoId(*id)).unwrap().light.exposure).collect();
    exposures.sort_by(f64::total_cmp);
    exposures.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    assert!(exposures.len() > 1, "every photo got the same exposure: {exposures:?}");
    // the master's style reached them
    assert!(targets.iter().all(|id| s.develop_of(PhotoId(*id)).unwrap().grain.amount > 0.0));
}

#[test]
fn apply_skips_references() {
    let (mut s, refs) = with_refs(3);
    let dir = store("apply-refs");
    learn(&mut s, &refs, &dir).unwrap();
    let r = s.execute("look.apply", &json!({"ids": refs, "store": dir})).unwrap();
    assert_eq!(r["processed"], 0);
    assert!(r["skipped"].as_array().unwrap().iter().all(|k| k["reason"] == "reference"));
}

#[test]
fn apply_skips_hand_edited_unless_forced() {
    let (mut s, refs) = with_refs(3);
    let dir = store("apply-edited");
    learn(&mut s, &refs, &dir).unwrap();
    let t = others(&mut s, &refs)[0];
    s.execute("develop.set", &json!({"ids": [t], "control": "light.shadows", "value": 40})).unwrap();
    let r = s.execute("look.apply", &json!({"ids": [t], "store": dir})).unwrap();
    assert_eq!(r["skipped"][0]["reason"], "edited");
    assert_eq!(s.develop_of(PhotoId(t)).unwrap().light.shadows, 40.0);
    let r = s.execute("look.apply", &json!({"ids": [t], "store": dir, "force": true})).unwrap();
    assert_eq!(r["processed"], 1);
}

#[test]
fn apply_marks_unreadable_photos_pending_and_resumes() {
    let dir = store("apply-offline");
    let (mut s, jpg_id, jpg) = session_with_jpeg(&dir);
    crate::demo::load(&mut s);
    let refs: Vec<u64> = s.visible().iter().map(|id| id.0).filter(|id| *id != jpg_id).take(3).collect();
    learn(&mut s, &refs, &dir).unwrap();
    let hidden = jpg.with_extension("away");
    std::fs::rename(&jpg, &hidden).unwrap(); // the drive is unplugged
    let r = s.execute("look.apply", &json!({"ids": [jpg_id], "store": dir})).unwrap();
    assert_eq!(r["pending"], json!([jpg_id]));
    assert_eq!(status_of(&run_json(&dir), jpg_id), "pending");
    assert!(s.catalog.photo(PhotoId(jpg_id)).unwrap().history.iter().all(|h| h.label != "Adaptive Look"));
    std::fs::rename(&hidden, &jpg).unwrap(); // plugged back in
    let r = s.execute("look.apply", &json!({"ids": [jpg_id], "store": dir})).unwrap();
    assert_eq!(r["processed"], 1);
    assert_eq!(status_of(&run_json(&dir), jpg_id), "done");
}

#[test]
fn apply_handles_photo_without_capture_time() {
    let dir = store("apply-noexif");
    let (mut s, jpg_id, _) = session_with_jpeg(&dir);
    crate::demo::load(&mut s);
    let refs: Vec<u64> = s.visible().iter().map(|id| id.0).filter(|id| *id != jpg_id).take(3).collect();
    learn(&mut s, &refs, &dir).unwrap();
    s.execute("look.apply", &json!({"ids": [jpg_id], "store": dir})).unwrap();
    let run = run_json(&dir);
    let photo = &run["photos"][jpg_id.to_string()];
    assert_eq!(photo["status"], "done");
    assert!(photo["reasons"].as_array().unwrap().iter().any(|r| r == "missingExif"));
}

#[test]
fn apply_does_not_redo_done_photos_for_the_same_profile() {
    let (mut s, refs) = with_refs(3);
    let dir = store("apply-done");
    learn(&mut s, &refs, &dir).unwrap();
    let t = others(&mut s, &refs)[..2].to_vec();
    s.execute("look.apply", &json!({"ids": t, "store": dir})).unwrap();
    let r = s.execute("look.apply", &json!({"ids": t, "store": dir})).unwrap();
    assert_eq!(r["processed"], 0);
    assert!(r["skipped"].as_array().unwrap().iter().all(|k| k["reason"] == "done"));
}

#[test]
fn apply_is_one_history_step_per_chunk_and_undoable() {
    let (mut s, refs) = with_refs(3);
    let dir = store("apply-undo");
    learn(&mut s, &refs, &dir).unwrap();
    let t = others(&mut s, &refs)[..3].to_vec();
    let before: Vec<_> = t.iter().map(|id| s.develop_of(PhotoId(*id)).unwrap()).collect();
    s.execute("look.apply", &json!({"ids": t, "store": dir})).unwrap();
    assert!(t.iter().all(|id| s.catalog.photo(PhotoId(*id)).unwrap().history.last().unwrap().label == "Adaptive Look"));
    s.execute("edit.undo", &json!({})).unwrap();
    let after: Vec<_> = t.iter().map(|id| s.develop_of(PhotoId(*id)).unwrap()).collect();
    assert_eq!(before, after);
}

#[test]
fn apply_writes_review_keywords_for_flagged_photos() {
    let dir = store("apply-review");
    let (mut s, jpg_id, _) = session_with_jpeg(&dir);
    crate::demo::load(&mut s);
    let refs: Vec<u64> = s.visible().iter().map(|id| id.0).filter(|id| *id != jpg_id).take(3).collect();
    learn(&mut s, &refs, &dir).unwrap();
    // the plain JPEG has no capture data (a reason); a threshold of 1 flags any photo with a reason
    let r = s.execute("look.apply", &json!({"ids": [jpg_id], "store": dir, "reviewThreshold": 1})).unwrap();
    assert_eq!(r["review"], 1);
    let kw = &s.catalog.photo(PhotoId(jpg_id)).unwrap().meta.keywords;
    assert!(kw.iter().any(|k| k == "Adaptive Look|Review"), "{kw:?}");
}

#[test]
fn reapply_with_new_profile_updates_and_clears_old_review_keywords() {
    let dir = store("apply-relearn");
    let (mut s, jpg_id, _) = session_with_jpeg(&dir);
    crate::demo::load(&mut s);
    let all: Vec<u64> = s.visible().iter().map(|id| id.0).filter(|id| *id != jpg_id).collect();
    for id in &all[..4] {
        s.execute("develop.set", &json!({"ids": [id], "control": "light.exposure", "value": 0.3})).unwrap();
    }
    learn(&mut s, &all[..3], &dir).unwrap();
    s.execute("look.apply", &json!({"ids": [jpg_id], "store": dir, "reviewThreshold": 1})).unwrap();
    assert!(s.catalog.photo(PhotoId(jpg_id)).unwrap().meta.keywords.iter().any(|k| k.starts_with("Adaptive Look|Review")));
    let first = s.develop_of(PhotoId(jpg_id)).unwrap();
    learn(&mut s, &all[1..4], &dir).unwrap(); // a new profile
    let r = s.execute("look.apply", &json!({"ids": [jpg_id], "store": dir})).unwrap();
    assert_eq!(r["processed"], 1, "a photo only the Adaptive Look developed is not protected");
    let kw = &s.catalog.photo(PhotoId(jpg_id)).unwrap().meta.keywords;
    assert!(!kw.iter().any(|k| k.starts_with("Adaptive Look|Review")), "{kw:?}");
    let _ = first;
}

// ---- look.status / look.validate ----

#[test]
fn status_sorts_by_score_descending() {
    let dir = store("status");
    let (mut s, jpg_id, _) = session_with_jpeg(&dir);
    crate::demo::load(&mut s);
    let all: Vec<u64> = s.visible().iter().map(|id| id.0).collect();
    let refs: Vec<u64> = all.iter().copied().filter(|id| *id != jpg_id).take(3).collect();
    learn(&mut s, &refs, &dir).unwrap();
    let targets: Vec<u64> = all.iter().copied().filter(|id| !refs.contains(id)).collect();
    let applied = s.execute("look.apply", &json!({"ids": targets, "store": dir})).unwrap();
    let r = s.execute("look.status", &json!({"store": dir})).unwrap();
    assert_eq!(r["done"], applied["processed"]);
    let done = r["done"].as_u64().unwrap() as usize;
    let scores: Vec<u64> = r["photos"].as_array().unwrap().iter().map(|p| p["score"].as_u64().unwrap()).collect();
    assert!(scores.windows(2).all(|w| w[0] >= w[1]), "{scores:?}");
    let csv = std::fs::read_to_string(dir.join("status.csv")).unwrap();
    assert_eq!(csv.lines().count(), done + 1);
}

/// Sets each photo's exposure to its automatic exposure plus `offset(i)`.
fn edit_from_auto(s: &mut Session, ids: &[u64], offset: impl Fn(usize) -> f64) {
    for (i, id) in ids.iter().enumerate() {
        s.execute("develop.auto", &json!({"ids": [id]})).unwrap();
        let e = s.develop_of(PhotoId(*id)).unwrap().light.exposure;
        s.execute("develop.set", &json!({"ids": [id], "control": "light.exposure", "value": e + offset(i)})).unwrap();
    }
}

fn validate_error(offset: impl Fn(usize) -> f64, tag: &str) -> f64 {
    let mut s = Session::with_demo();
    let ids: Vec<u64> = s.visible().iter().map(|id| id.0).collect();
    edit_from_auto(&mut s, &ids, offset);
    let n = ids.len() / 2;
    let r = s.execute("look.validate", &json!({"refs": ids[..n], "holdout": ids[n..], "store": store(tag)})).unwrap();
    assert_eq!(r["photos"].as_array().unwrap().len(), ids.len() - n);
    r["meanDeltaE"].as_f64().unwrap()
}

#[test]
fn validate_reports_lower_error_for_consistent_editor() {
    let consistent = validate_error(|_| 0.4, "val-consistent");
    let erratic = validate_error(|i| [1.5, -1.2, 0.9, -1.5, 1.1, -0.8][i % 6], "val-erratic");
    assert!(consistent < erratic, "consistent {consistent} vs erratic {erratic}");
}

#[test]
fn validate_does_not_change_any_photo() {
    let (mut s, ids) = with_refs(4);
    let holdout: Vec<u64> = others(&mut s, &ids)[..2].to_vec();
    let before: Vec<_> = holdout.iter().map(|id| (**s.catalog.photo(PhotoId(*id)).unwrap()).clone()).collect();
    let dir = store("val-ro");
    s.execute("look.validate", &json!({"refs": ids, "holdout": holdout, "store": dir})).unwrap();
    let after: Vec<_> = holdout.iter().map(|id| (**s.catalog.photo(PhotoId(*id)).unwrap()).clone()).collect();
    assert_eq!(before, after);
    assert!(!dir.join("profile.json").exists(), "validating does not replace the learnt look");
    assert!(std::fs::read_dir(&dir).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with("validation-")));
}

// ---- final review fixes ----

#[test]
fn apply_redoes_a_done_photo_whose_adaptive_step_was_undone() {
    let (mut s, refs) = with_refs(3);
    let dir = store("apply-undone");
    learn(&mut s, &refs, &dir).unwrap();
    let t = others(&mut s, &refs)[0];
    s.execute("look.apply", &json!({"ids": [t], "store": dir})).unwrap();
    s.execute("edit.undo", &json!({})).unwrap();
    let r = s.execute("look.apply", &json!({"ids": [t], "store": dir})).unwrap();
    assert_eq!(r["processed"], 1, "run.json says done, the photo says otherwise: {r}");
}

#[test]
fn is_protected_sees_edits_without_a_history_step() {
    let mut s = Session::with_demo();
    let id = s.visible()[0];
    let mut p = (**s.catalog.photo(id).unwrap()).clone();
    assert_eq!(crate::cmd::look_is_protected(&p), None, "a fresh demo photo is not protected");
    // a sidecar read, a cleared history or a virtual copy: settings changed, no step to show it
    let mut d = (*p.develop).clone();
    d.light.shadows += 30.0;
    p.develop = std::sync::Arc::new(d);
    p.history.clear();
    assert_eq!(crate::cmd::look_is_protected(&p), Some("edited"));
}

#[test]
fn apply_skips_virtual_copies_of_references() {
    let mut s = Session::with_demo();
    let refs: Vec<u64> = s.visible().iter().take(3).map(|id| id.0).collect();
    let dir = store("apply-vcopy");
    learn(&mut s, &refs, &dir).unwrap();
    s.execute("photo.virtualCopy", &json!({"ids": [refs[0]]})).unwrap();
    let copy = s.catalog.photos().find(|p| p.copy_of == Some(PhotoId(refs[0]))).unwrap().id.0;
    let r = s.execute("look.apply", &json!({"ids": [copy], "store": dir})).unwrap();
    assert_eq!(r["processed"], 0, "{r}");
    assert_eq!(r["skipped"][0]["reason"], "reference");
}

#[test]
fn reapply_with_new_profile_changes_settings() {
    let mut s = Session::with_demo();
    let all: Vec<u64> = s.visible().iter().map(|id| id.0).collect();
    edit_from_auto(&mut s, &all[..3], |_| 0.0);
    edit_from_auto(&mut s, &all[3..6], |_| 1.0);
    let dir = store("apply-relearn2");
    let t = all[7];
    learn(&mut s, &all[..3], &dir).unwrap();
    s.execute("look.apply", &json!({"ids": [t], "store": dir})).unwrap();
    let first = s.develop_of(PhotoId(t)).unwrap().light.exposure;
    learn(&mut s, &all[3..6], &dir).unwrap();
    let r = s.execute("look.apply", &json!({"ids": [t], "store": dir})).unwrap();
    assert_eq!(r["processed"], 1);
    let second = s.develop_of(PhotoId(t)).unwrap().light.exposure;
    assert!(second > first + 0.3, "a brighter look must brighten the photo: {first} → {second}");
}

#[test]
fn user_white_balance_is_read_as_the_render_sees_it() {
    // a raw shot at 5000 K, its white balance left as shot: the temp field is only a placeholder
    let info = lightcraft_pipeline::SourceInfo { raw: true, as_shot_temp: 5000.0, ..Default::default() };
    let mut d = lightcraft_develop::DevelopSettings::default();
    d.wb.mode = lightcraft_develop::WbMode::AsShot;
    d.wb.temp = 9000.0;
    let a = crate::cmd::look_user_adaptive(&d, &info);
    assert!((a.mired - 1e6 / 5000.0).abs() < 1.0, "read {} mired, the render uses 200", a.mired);
}

// ---- V2: the apply job ----

fn prepared(s: &mut Session, ids: &[u64], dir: &Path) -> (crate::look_job::ApplyJob, crate::look_job::Prepared) {
    crate::look_job::prepare(s, &json!({"ids": ids, "store": dir})).unwrap()
}

/// Runs `job`, applying each chunk at once; `stop_after` chunks with photos, then cancels.
fn run_job(
    s: &mut Session,
    job: crate::look_job::ApplyJob,
    prep: &crate::look_job::Prepared,
    stop_after: Option<usize>,
) -> Vec<crate::look_job::ChunkOutcome> {
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let mut out = Vec::new();
    job.run(&cancel, &mut |_, _| {}, &mut |c| {
        let o = crate::look_job::apply_chunk(s, prep, c).unwrap();
        if o.processed > 0 && stop_after.is_some_and(|n| out.iter().filter(|o: &&crate::look_job::ChunkOutcome| o.processed > 0).count() + 1 >= n) {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        out.push(o);
    });
    out
}

/// Demo photos the Adaptive Look may develop (not references, not pre-edited).
fn plain_targets(s: &mut Session, refs: &[u64], n: usize) -> Vec<u64> {
    others(s, refs).into_iter().filter(|id| crate::cmd::look_is_protected(s.catalog.photo(PhotoId(*id)).unwrap()).is_none()).take(n).collect()
}

#[test]
fn apply_job_leaves_photos_edited_during_the_run() {
    let (mut s, refs) = with_refs(3);
    let dir = store("job-edited");
    learn(&mut s, &refs, &dir).unwrap();
    let t = plain_targets(&mut s, &refs, 3);
    let (job, prep) = prepared(&mut s, &t, &dir);
    s.execute("develop.set", &json!({"ids": [t[0]], "control": "light.shadows", "value": 40})).unwrap();
    let out = run_job(&mut s, job, &prep, None);
    assert_eq!(out.iter().flat_map(|o| o.changed.clone()).collect::<Vec<_>>(), vec![t[0]]);
    assert_eq!(s.develop_of(PhotoId(t[0])).unwrap().light.shadows, 40.0);
    let run = run_json(&dir);
    assert_eq!(run["photos"][t[0].to_string()]["reason"], "changed");
    for id in &t[1..] {
        assert_eq!(s.catalog.photo(PhotoId(*id)).unwrap().history.last().unwrap().label, "Adaptive Look");
    }
}

#[test]
fn apply_job_cancelled_keeps_applied_chunks_and_resumes() {
    let (mut s, refs) = with_refs(3);
    let dir = store("job-cancel");
    learn(&mut s, &refs, &dir).unwrap();
    let t = plain_targets(&mut s, &refs, 6);
    assert_eq!(t.len(), 6);
    let (mut job, prep) = prepared(&mut s, &t, &dir);
    job.chunk = 2;
    run_job(&mut s, job, &prep, Some(1));
    let run = run_json(&dir);
    let done: Vec<u64> = t.iter().copied().filter(|id| status_of(&run, *id) == "done").collect();
    assert_eq!(done.len(), 2, "one chunk of two, then cancelled");
    let r = s.execute("look.apply", &json!({"ids": t, "store": dir})).unwrap();
    assert_eq!(r["processed"], 4);
    assert_eq!(r["skipped"].as_array().unwrap().len(), 2);
}

#[test]
fn apply_job_chunk_from_another_library_is_refused() {
    let (mut s, refs) = with_refs(3);
    let dir = store("job-library");
    learn(&mut s, &refs, &dir).unwrap();
    let t = plain_targets(&mut s, &refs, 2);
    let (job, prep) = prepared(&mut s, &t, &dir);
    let mut other = Session::with_demo(); // each session is a library generation of its own
    assert_ne!(other.library_generation(), s.library_generation(), "the test needs two libraries");
    let before = other.commits();
    let mut errors = 0;
    job.run(&std::sync::atomic::AtomicBool::new(false), &mut |_, _| {}, &mut |c| {
        if crate::look_job::apply_chunk(&mut other, &prep, c).is_err() {
            errors += 1;
        }
    });
    assert!(errors > 0);
    assert_eq!(other.commits(), before);
}

#[test]
fn apply_job_unreadable_source_is_pending() {
    let dir = store("job-offline");
    let (mut s, jpg_id, jpg) = session_with_jpeg(&dir);
    crate::demo::load(&mut s);
    let refs: Vec<u64> = s.visible().iter().map(|id| id.0).filter(|id| *id != jpg_id).take(3).collect();
    learn(&mut s, &refs, &dir).unwrap();
    let (job, prep) = prepared(&mut s, &[jpg_id], &dir);
    std::fs::rename(&jpg, jpg.with_extension("away")).unwrap(); // unplugged after the run started
    let out = run_job(&mut s, job, &prep, None);
    assert_eq!(out.iter().flat_map(|o| o.pending.clone()).collect::<Vec<_>>(), vec![jpg_id]);
    assert_eq!(status_of(&run_json(&dir), jpg_id), "pending");
}

// ---- V2: menus, learning from the selection, the review album ----

fn albums_named(s: &Session, name: &str) -> Vec<u64> {
    s.catalog.albums().filter(|a| a.name == name).map(|a| a.id.0).collect()
}

#[test]
fn apply_creates_the_review_smart_album_once() {
    let dir = store("review-album");
    let (mut s, jpg_id, _) = session_with_jpeg(&dir);
    crate::demo::load(&mut s);
    let refs: Vec<u64> = s.visible().iter().map(|id| id.0).filter(|id| *id != jpg_id).take(3).collect();
    learn(&mut s, &refs, &dir).unwrap();
    s.execute("look.apply", &json!({"ids": [jpg_id], "store": dir, "reviewThreshold": 1})).unwrap();
    s.execute("look.apply", &json!({"ids": [jpg_id], "store": dir, "reviewThreshold": 1, "force": true})).unwrap();
    let albums = albums_named(&s, crate::look_job::REVIEW_ALBUM);
    assert_eq!(albums.len(), 1, "one review album, however many runs");
    s.execute("library.source", &json!({"kind": "album", "id": albums[0]})).unwrap();
    assert!(s.visible().contains(&PhotoId(jpg_id)), "the flagged photo is in the review album");
}

#[test]
fn learn_defaults_to_the_selection() {
    let (mut s, ids) = with_refs(3);
    s.execute("library.select", &json!({"ids": ids, "active": ids[1]})).unwrap();
    let dir = store("learn-selection");
    let r = s.execute("look.learn", &json!({"store": dir})).unwrap();
    assert_eq!(r["references"], 3);
    assert_eq!(r["master"], ids[1], "the active photo is the master");
}

#[test]
fn look_commands_are_in_the_photo_menu() {
    let menu = |id: &str| crate::cmd::command_specs().iter().find(|c| c.id == id).map(|c| c.menu.to_vec()).unwrap();
    for id in ["look.learn", "look.apply", "look.status"] {
        assert_eq!(menu(id), vec!["Photo", "Adaptive Look"], "{id}");
    }
    assert!(menu("look.validate").is_empty(), "validation stays a command-line tool");
}

// ---- contrast and depth ----

fn profile_json(dir: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(dir.join("profile.json")).unwrap()).unwrap()
}

#[test]
fn learn_leaves_the_contrast_fit_off_when_it_does_not_bring_references_closer() {
    // an editor whose look is the same slider moves on every photo: the deltas already carry it
    let mut s = Session::with_demo();
    let ids: Vec<u64> = s.visible().iter().take(8).map(|id| id.0).collect();
    edit_from_auto(&mut s, &ids, |_| 0.4);
    let dir = store("contrast-off");
    let r = learn(&mut s, &ids, &dir).unwrap();
    assert_eq!(r["contrastFit"]["on"], false, "{r}");
    assert!(profile_json(&dir)["contrast_pull"].is_null());
}

#[test]
fn contrast_fit_keeps_the_masters_curve_shape_and_bounded_sliders() {
    let mut s = Session::with_demo();
    let ids: Vec<u64> = s.visible().iter().map(|id| id.0).collect();
    let refs = &ids[..4];
    for id in refs {
        for (ctl, v) in [("light.contrast", 60.0), ("effects.clarity", 40.0), ("curve.darks", -25.0), ("curve.lights", 30.0)] {
            s.execute("develop.set", &json!({"ids": [id], "control": ctl, "value": v})).unwrap();
        }
    }
    let dir = store("contrast-on");
    learn(&mut s, refs, &dir).unwrap();
    // turn the fit on whatever learning decided, with the strongest pull
    let mut p = profile_json(&dir);
    p["contrast_pull"] = json!(0.6);
    std::fs::write(dir.join("profile.json"), serde_json::to_string(&p).unwrap()).unwrap();
    let targets = others(&mut s, refs)[..4].to_vec();
    let r = s.execute("look.apply", &json!({"ids": targets, "store": dir})).unwrap();
    assert_eq!(r["processed"], 4, "{r}");
    let master = s.develop_of(PhotoId(refs[0])).unwrap();
    for id in &targets {
        let d = s.develop_of(PhotoId(*id)).unwrap();
        assert!((d.effects.clarity - master.effects.clarity).abs() <= 30.0 + 1e-9, "clarity {}", d.effects.clarity);
        assert!(d.curve.darks < 0.0 && d.curve.lights > 0.0, "the S stays an S: {:?}", d.curve);
        let ratio = d.curve.lights / master.curve.lights;
        assert!((0.85 - 1e-9..=1.15 + 1e-9).contains(&ratio), "curve bent by {ratio}");
        assert!((d.curve.darks / master.curve.darks - ratio).abs() < 1e-9, "every region scales alike");
    }
}
