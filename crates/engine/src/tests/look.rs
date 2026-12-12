//! Adaptive Look commands (`look.*`) on the demo library.
use std::path::PathBuf;

use lightcraft_catalog::HistoryStep;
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

fn learn(s: &mut Session, refs: &[u64], dir: &PathBuf) -> crate::Result<Value> {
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
