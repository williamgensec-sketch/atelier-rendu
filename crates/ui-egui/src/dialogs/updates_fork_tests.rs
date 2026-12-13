//! The fork's updates: the official feed would offer a build without the Adaptive Look (and one
//! craft-update refuses to install over an unsigned fork build), so the app points at the fork's
//! releases page instead and never checks at start.
#![allow(clippy::unwrap_used, reason = "test-only fixtures clippy does not see as tests")]
use super::*;
use std::sync::{Arc, Mutex};

fn app_recording_urls() -> (LightcraftApp, Arc<Mutex<Vec<String>>>) {
    let opened = Arc::new(Mutex::new(Vec::new()));
    let log = opened.clone();
    let services = crate::Services {
        open_url: Some(Box::new(move |url: &str| {
            log.lock().unwrap().push(url.to_string());
            Ok(())
        })),
        ..Default::default()
    };
    (LightcraftApp::new(lightcraft_engine::Session::new(), services), opened)
}

#[test]
fn check_for_updates_opens_the_fork_releases() {
    let (mut app, opened) = app_recording_urls();
    app.run("app.checkForUpdates", serde_json::json!({})).unwrap();
    assert_eq!(*opened.lock().unwrap(), vec![crate::fork::RELEASES_URL.to_string()]);
    assert!(!app.updates_rt.check_requested, "the official feed is never asked");
}

#[test]
fn startup_never_asks_the_official_feed() {
    let (mut app, _) = app_recording_urls();
    app.set_startup_update_check(true);
    assert!(!app.updates_rt.startup_check);
}
