//! What the game and gateway share on this machine: a private folder for
//! the socket between them, and a lock so only one of each runs at a time.

use std::fs::{File, OpenOptions, TryLockError};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Private to the user running the server, so nobody else on the machine can
/// stand in for the gateway or the game.
pub const RUN_DIR: &str = "data/run";
pub const SOCKET_PATH: &str = "data/run/rustmud.sock";

/// Makes the run folder if needed and limits it to its owner. Fails if the
/// folder belongs to another user.
pub fn prepare_run_dir(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let meta = std::fs::metadata(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if meta.uid() != own_uid(dir)? {
        return Err(format!("{} belongs to another user", dir.display()));
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
        .map_err(|e| format!("{}: {e}", dir.display()))
}

/// This process's user: the owner of a file it has just made.
fn own_uid(dir: &Path) -> Result<u32, String> {
    let probe = dir.join(format!(".uid-{}", std::process::id()));
    let made = OpenOptions::new().write(true).create_new(true).open(&probe)
        .and_then(|f| f.metadata()).map(|m| m.uid());
    let _ = std::fs::remove_file(&probe);
    made.map_err(|e| format!("{}: {e}", probe.display()))
}

/// Takes the lock `<dir>/<name>.lock`, held until the returned file is
/// dropped or the process ends. Fails if another process holds it.
pub fn lock(dir: &Path, name: &str) -> Result<File, String> {
    let path: PathBuf = dir.join(format!("{name}.lock"));
    let file = OpenOptions::new().create(true).truncate(false).write(true).open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(format!("another {name} is already running ({} is locked)", path.display())),
        Err(TryLockError::Error(e)) => Err(format!("{}: {e}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_holder_at_a_time() {
        let dir = std::env::temp_dir().join(format!("rustmud-instance-{}", std::process::id()));
        prepare_run_dir(&dir).unwrap();
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        let held = lock(&dir, "game").unwrap();
        assert!(lock(&dir, "game").unwrap_err().contains("already running"));
        assert!(lock(&dir, "gateway").is_ok(), "each name is its own lock");
        drop(held);
        assert!(lock(&dir, "game").is_ok(), "free again once released");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
