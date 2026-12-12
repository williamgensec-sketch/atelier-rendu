//! Where the Adaptive Look keeps its files, and how it writes them.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::cmd::{bad, str_param};
use crate::{Result, Session};

pub(crate) const PROFILE: &str = "profile.json";
pub(crate) const RUN: &str = "run.json";

/// The data folder: `store` when given, else `<library>/adaptive-look` for a library on disk. Created.
pub(crate) fn dir(s: &Session, p: &Value, c: &str) -> Result<PathBuf> {
    let dir = match str_param(p, "store") {
        Some(d) => {
            let d = PathBuf::from(d);
            s.check_write_target(&d.join(PROFILE).to_string_lossy()).map_err(|e| bad(c, e))?;
            d
        }
        None => match s.library.as_ref().filter(|l| l.on_disk) {
            Some(l) => l.dir.join("adaptive-look"),
            None => return Err(bad(c, "Adaptive Look needs a library saved on disk, or a `store` folder")),
        },
    };
    std::fs::create_dir_all(&dir).map_err(|e| bad(c, format!("{}: {e}", dir.display())))?;
    Ok(dir)
}

/// Writes `value` as pretty JSON through a temporary file, so a reader never sees half a file.
pub(crate) fn write_json(path: &Path, value: &impl Serialize) -> std::result::Result<(), String> {
    let text = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Reads a JSON file; `Ok(None)` when it doesn't exist.
pub(crate) fn read_json<T: DeserializeOwned>(path: &Path) -> std::result::Result<Option<T>, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}
