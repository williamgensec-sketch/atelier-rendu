//! This build is the user's own fork of LightCraft, with the Adaptive Look. Its updates come from
//! the fork's releases page: the official feed would offer a build without the Adaptive Look, and
//! craft-update installs only bundles signed by the LightCraft team, which a fork build is not.

/// Where the fork's builds are published (a .dmg per release).
pub const RELEASES_URL: &str = "https://github.com/williamgensec-sketch/atelier-rendu/releases";

/// Updates come from [`RELEASES_URL`], never from the official feed.
pub const UPDATES_FROM_FORK: bool = true;

/// Help › Check for Updates…: opens the releases page.
pub(crate) fn check_for_updates(app: &mut crate::LightcraftApp) -> Result<serde_json::Value, String> {
    crate::links::open(app, RELEASES_URL).map_err(|_| format!("{} {RELEASES_URL}", crate::i18n::tr("New versions are published at")))
}
