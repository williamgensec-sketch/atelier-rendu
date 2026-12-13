//! Adaptive Look (`look.*`): learn a look from a few photos the person developed by hand, then
//! develop the others towards it, each with settings of its own. The logic lives in
//! `lightcraft-look`; these commands load previews, render and write settings. Design:
//! `docs/superpowers/specs/2026-12-12-rendu-adaptatif-design.md`.

pub(crate) mod analyze;
mod apply;
mod report;
pub(crate) mod store;

use lightcraft_catalog::{Photo, PhotoId};
use lightcraft_look::params::MIN_REFS;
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
pub(crate) fn build_profile(s: &mut Session, refs: &[PhotoId], master: PhotoId, c: &str) -> Result<(Profile, Vec<Value>)> {
    if refs.len() < MIN_REFS {
        return Err(bad(c, format!("needs at least {MIN_REFS} reference photos, got {}", refs.len())));
    }
    if let Some(id) = refs.iter().find(|id| s.catalog.photo(**id).is_none()) {
        return Err(bad(c, format!("no such photo: {}", id.0)));
    }
    let (mut references, mut offline) = (Vec::new(), Vec::new());
    for &id in refs {
        match analyze::analyze(s, id) {
            Ok(a) => {
                let user = analyze::normalized(s.develop_of(id).as_deref().cloned().unwrap_or_default(), &a.info);
                references.push(Reference { id: id.0, fingerprint: a.fingerprint, delta: user_adaptive(&user, &a.info) - a.base_adaptive });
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
    Ok((Profile::build(master.0, style, references), warnings))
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
    let (profile, warnings) = build_profile(s, &refs, master, C)?;
    store::write_json(&dir.join(store::PROFILE), &profile).map_err(|e| bad(C, e))?;
    Ok(json!({"profile": profile.id(), "references": profile.references.len(), "master": master.0, "styleWarnings": warnings}))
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
            "{refs: [photo ids], holdout: [photo ids developed by hand, not in refs], store?} → {meanDeltaE, meanExposureGapEv, photos: [{id, deltaE, exposureGapEv, sliders}]} — learns from refs and predicts each holdout photo's adaptive settings (keeping its own style), compares renders with the person's; changes no photo or profile; writes validation-<date>.csv",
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
        "{refs?: [photo ids, at least 3, developed by hand] (default: the selection), master?: one of refs (whose style every photo gets; default the active photo when refs is the selection, else the first), store?: folder (default <library>/adaptive-look)} → {profile, references, master, styleWarnings: [{id, fields}]} — learns how each reference differs from its automatic settings; changes no photo",
        always,
        learn
        ),
    ]
}
