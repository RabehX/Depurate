//! Saving files so that a crash or power cut never leaves half of one behind.

use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::time::{Duration, SystemTime};

/// Replaces a file in one step. Only root can read the result.
pub fn save_private(path: &Path, data: &[u8]) -> Result<(), String> {
    save(path, data, 0o600)
}

/// Replaces a file in one step.
pub fn save(path: &Path, data: &[u8], mode: u32) -> Result<(), String> {
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    let saved = make_private_dir(path.parent().unwrap_or(Path::new("/")))
        .and_then(|()| write_synced(&tmp, data, mode))
        .and_then(|()| fs::rename(&tmp, path));
    saved.map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("save {}: {e}", path.display())
    })
}

pub fn make_private_dir(dir: &Path) -> std::io::Result<()> {
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

fn write_synced(path: &Path, data: &[u8], mode: u32) -> std::io::Result<()> {
    let mut file = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(mode).open(path)?;
    // The mode above only applies to new files.
    file.set_permissions(fs::Permissions::from_mode(mode))?;
    file.write_all(data)?;
    file.sync_all()
}

/// Whether a downloaded file is due for another download. A missing or empty file is.
pub fn is_stale(path: &Path, max_age: Duration) -> bool {
    let modified = fs::metadata(path).ok().filter(|file| file.len() > 0).and_then(|file| file.modified().ok());
    let age = modified.and_then(|time| SystemTime::now().duration_since(time).ok());
    age.is_none_or(|age| age >= max_age)
}
