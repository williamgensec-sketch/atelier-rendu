//! Adaptive Look (`look.*`): learn a look from a few photos the person developed by hand, then
//! develop the others towards it, each with settings of its own. The logic lives in
//! `lightcraft-look`; these commands load previews, render and write settings. Design:
//! `docs/superpowers/specs/2026-12-12-rendu-adaptatif-design.md`.

pub(crate) mod analyze;
mod apply;
mod report;
pub(crate) mod store;

use lightcraft_catalog::{Photo, PhotoId};
use lightcraft_look::params::{CONTRAST_MIN_GAIN, CONTRAST_PULLS, MIN_REFS};
use lightcraft_look::profile::{Profile, Reference};
use lightcraft_look::{extract, style_differences};
use serde_json::{Value, json};

use super::{CommandSpec, always, bad, cmd, has_selection};
use crate::{Result, Session};

/// History label of every Adaptive Look change.
pub(crate) const LABEL: &str = "Adaptive Look";

/// History steps that are not the person's own edits.
const NOT_EDITS: [&str; 4] = ["Import adjustments", "Virtual Copy", "Cleared History", LABEL];

/// Why `look.apply` must leave `photo` alone (`None` when it may develop it): its latest change is
/// not the Adaptive Look's and it is the person's own edit, shown by a history step or, when no step
/// shows it (a sidecar read, a cleared history, a virtual copy), by settings that differ from the
/// import settings. Errs on the side of leaving photos alone.
pub(crate) fn is_protected(photo: &Photo) -> Option<&'static str> {
    if photo.history.last().is_some_and(|step| step.label == LABEL) {
        return None;
    }
    let edited_step = photo.history.iter().any(|step| !NOT_EDITS.contains(&step.label.as_str()));
    (edited_step || *photo.develop != photo.import_defaults()).then_some("edited")
}

/// Whether the Adaptive Look's own change is the photo's latest (what `run.json`'s "done" claims).
pub(crate) fn is_done(photo: &Photo) -> bool {
    photo.history.last().is_some_and(|step| step.label == LABEL)
}

pub(crate) fn id_list(p: &Value, key: &str, c: &str) -> Result<Vec<PhotoId>> {
    let Some(Value::Array(a)) = p.get(key) else {
        return Err(bad(c, format!("`{key}` must be a list of photo ids")));
    };
    a.iter().map(|v| v.as_u64().map(PhotoId).ok_or_else(|| bad(c, format!("`{key}` must be photo ids (whole numbers)")))).collect()
}

/// The person's adaptive settings in `user`, its white balance as the render applies it (in AsShot
/// or preset modes the temperature field is only a placeholder).
pub(crate) fn user_adaptive(user: &lightcraft_develop::DevelopSettings, info: &lightcraft_pipeline::SourceInfo) -> lightcraft_look::Adaptive {
    let (temp, tint) = lightcraft_pipeline::auto::current_wb(info, user);
    lightcraft_look::Adaptive { mired: lightcraft_look::adaptive::mired(temp), tint, ..extract(user) }
}

/// Builds a profile from `refs` (each developed by hand) with `master`'s style, and the style
/// warnings: references whose style differs from the master's. Changes nothing.
pub(crate) fn build_profile(s: &mut Session, refs: &[PhotoId], master: PhotoId, c: &str) -> Result<(Profile, Vec<Value>, ContrastFit)> {
    if refs.len() < MIN_REFS {
        return Err(bad(c, format!("needs at least {MIN_REFS} reference photos, got {}", refs.len())));
    }
    if let Some(id) = refs.iter().find(|id| s.catalog.photo(**id).is_none()) {
        return Err(bad(c, format!("no such photo: {}", id.0)));
    }
    let (mut references, mut offline, mut analysed) = (Vec::new(), Vec::new(), Vec::new());
    for &id in refs {
        match analyze::analyze(s, id) {
            Ok(a) => {
                let user = analyze::normalized(s.develop_of(id).as_deref().cloned().unwrap_or_default(), &a.info);
                let signature = Some(analyze::contrast_of(&a.src, &a.info, &user).signature);
                references.push(Reference {
                    id: id.0,
                    fingerprint: a.fingerprint.clone(),
                    delta: user_adaptive(&user, &a.info) - a.base_adaptive,
                    signature,
                    auto_signature: Some(a.base_contrast.signature),
                });
                analysed.push((a, user));
            }
            Err(_) => offline.push(id.0),
        }
    }
    if !offline.is_empty() {
        return Err(bad(c, format!("these reference photos cannot be read (offline or missing): {offline:?}")));
    }
    let style = s.develop_of(master).as_deref().cloned().unwrap_or_default();
    let warnings: Vec<Value> = refs
        .iter()
        .filter(|id| **id != master)
        .filter_map(|id| {
            let d = s.develop_of(*id)?;
            let fields = style_differences(&style, &d);
            (!fields.is_empty()).then(|| json!({"id": id.0, "fields": fields}))
        })
        .collect();
    let mut profile = Profile::build(master.0, style, references);
    let fit = calibrate_contrast(&profile, &analysed);
    profile.contrast_pull = fit.pull;
    Ok((profile, warnings, fit))
}

/// What `look.learn` found out about the contrast and depth fit on the references.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ContrastFit {
    /// The pull kept, `None` when the fit stays off.
    pub pull: Option<f64>,
    /// Mean colour difference (CIEDE2000) to the person's edits without the fit and with the pull kept.
    pub delta_e_without: f64,
    pub delta_e_with: f64,
}

/// Tries the contrast fit on the references, each predicted from the others (keeping its own
/// style, as `look.validate` does), with each of [`CONTRAST_PULLS`]; keeps the pull whose renders
/// come closest to the person's, and only if it beats no fit by [`CONTRAST_MIN_GAIN`].
fn calibrate_contrast(profile: &Profile, analysed: &[(analyze::Analysis, lightcraft_develop::DevelopSettings)]) -> ContrastFit {
    use lightcraft_look::measure::mean_delta_e;
    use rayon::prelude::*;
    if profile.references.len() < MIN_REFS || profile.references.len() != analysed.len() {
        return ContrastFit::default();
    }
    // per reference: the error without the fit, then with each pull
    let errors: Vec<Vec<f64>> = (0..analysed.len())
        .into_par_iter()
        .map(|i| {
            let (a, user) = &analysed[i];
            let others: Vec<Reference> = profile.references.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, r)| r.clone()).collect();
            let mut sub = Profile::build(profile.master, profile.style.clone(), others);
            let theirs = analyze::render_image(&a.src, &a.info, user);
            let mut predicted = user.clone();
            sub.contrast_pull = None;
            lightcraft_look::apply(&mut predicted, &(a.base_adaptive + sub.predict(&a.fingerprint).delta));
            let mut out = vec![mean_delta_e(&theirs, &analyze::render_image(&a.src, &a.info, &predicted)).unwrap_or(0.0)];
            for pull in CONTRAST_PULLS {
                sub.contrast_pull = Some(pull);
                let mut d = predicted.clone();
                if let Some(c) = sub.predict(&a.fingerprint).contrast {
                    analyze::match_contrast(a, &mut d, &c.for_photo(&a.base_contrast.signature));
                }
                out.push(mean_delta_e(&theirs, &analyze::render_image(&a.src, &a.info, &d)).unwrap_or(0.0));
            }
            out
        })
        .collect();
    let n = errors.len() as f64;
    let mean = |k: usize| errors.iter().map(|e| e.get(k).copied().unwrap_or(0.0)).sum::<f64>() / n;
    let without = mean(0);
    let best = (0..CONTRAST_PULLS.len()).map(|k| (CONTRAST_PULLS[k], mean(k + 1))).min_by(|a, b| a.1.total_cmp(&b.1));
    match best {
        Some((pull, with)) if with < without * (1.0 - CONTRAST_MIN_GAIN) => {
            ContrastFit { pull: Some(pull), delta_e_without: without, delta_e_with: with }
        }
        _ => ContrastFit { pull: None, delta_e_without: without, delta_e_with: without },
    }
}

fn learn(s: &mut Session, p: &Value) -> Result<Value> {
    const C: &str = "look.learn";
    let refs = match p.get("refs") {
        None | Some(Value::Null) => s.selection.ids.clone(),
        Some(_) => id_list(p, "refs", C)?,
    };
    let default_master = s.selection.active.filter(|a| p.get("refs").is_none() && refs.contains(a)).or_else(|| refs.first().copied());
    let master = match p.get("master") {
        None | Some(Value::Null) => default_master.unwrap_or(PhotoId(0)),
        Some(v) => v.as_u64().map(PhotoId).filter(|m| refs.contains(m)).ok_or_else(|| bad(C, "`master` must be one of `refs`"))?,
    };
    let dir = store::dir(s, p, C)?;
    let (profile, warnings, fit) = build_profile(s, &refs, master, C)?;
    store::write_json(&dir.join(store::PROFILE), &profile).map_err(|e| bad(C, e))?;
    Ok(json!({
        "profile": profile.id(),
        "references": profile.references.len(),
        "master": master.0,
        "styleWarnings": warnings,
        "contrastFit": {"on": fit.pull.is_some(), "pull": fit.pull, "deltaEWithout": fit.delta_e_without, "deltaEWith": fit.delta_e_with},
    }))
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        cmd!(
            query "look.status",
            "Adaptive Look Status",
            ["Photo", "Adaptive Look"],
            None,
            "{store?} → {profileId, done, pending, skipped, review, photos: [{id, file, score, reasons, sequence}] (done photos, highest score first)} — also writes status.csv in the data folder",
            always,
            report::status
        ),
        cmd!(
            query "look.validate",
            "Validate Adaptive Look",
            [],
            None,
            "{refs: [photo ids], holdout: [photo ids developed by hand, not in refs], store?} → {meanDeltaE, meanDeltaEWithoutContrastFit, meanExposureGapEv, photos: [{id, deltaE, deltaEWithoutContrastFit, exposureGapEv, sliders}]} — learns from refs and predicts each holdout photo's adaptive settings and contrast (keeping its own style), compares renders with the person's; changes no photo or profile; writes validation-<date>.csv",
            always,
            report::validate
        ),
        CommandSpec {
            // `ids` from the command line or an agent; the selection from the menu
            explicit_targets: true,
            ..cmd!(
                "look.apply",
                "Apply Adaptive Look",
                ["Photo", "Adaptive Look"],
                None,
                "{ids?, force?: bool (also develop photos edited by hand, and photos already done), reviewThreshold?: 0–100 (default 60), chunk?: photos per history step (default 200), store?} → {processed, pending: [ids that cannot be read now, tried again next run], skipped: [{id, reason: reference|edited|done}], review: photos flagged `Adaptive Look|Review`} — develops each photo with its own settings towards the learnt look; one history step per 200 photos",
                has_selection,
                apply::run
            )
        },
        cmd!(
        query "look.learn",
        "Learn Adaptive Look from Selection",
        ["Photo", "Adaptive Look"],
        None,
        "{refs?: [photo ids, at least 3, developed by hand] (default: the selection), master?: one of refs (whose style every photo gets; default the active photo when refs is the selection, else the first), store?: folder (default <library>/adaptive-look)} → {profile, references, master, styleWarnings: [{id, fields}], contrastFit: {on, pull, deltaEWithout, deltaEWith}} — learns how each reference differs from its automatic settings, and whether matching their contrast and depth (each reference predicted from the others) comes closer to the person's edits; changes no photo",
        always,
        learn
        ),
    ]
}
