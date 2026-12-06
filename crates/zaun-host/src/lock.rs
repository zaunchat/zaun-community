//! One host per `simplex-client` store. Two clients on one store would corrupt its ratchets,
//! so the host holds an OS file lock while it runs, taken before the client starts. (Since
//! 0.5, `simplex-client` also locks `chat.db.lock` while its store is open.) The lock is
//! released when the process exits, however it exits.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

/// The lock file inside the store directory.
pub const LOCK_FILE: &str = "zaun-host.lock";

/// Held while a host uses a store directory.
#[derive(Debug)]
pub struct StoreLock {
    _file: File,
}

/// The lock could not be taken.
#[derive(Debug, thiserror::Error)]
pub enum LockError {
    /// Another process holds it.
    #[error("another zaun-host is already running on {0}")]
    Busy(PathBuf),
    /// An I/O error.
    #[error("{path}: {source}")]
    Io {
        /// The lock file.
        path: PathBuf,
        /// The cause.
        source: std::io::Error,
    },
}

fn open(dir: &Path) -> Result<(PathBuf, File), LockError> {
    let path = dir.join(LOCK_FILE);
    let io = |source| LockError::Io {
        path: path.clone(),
        source,
    };
    // The store directory holds the SimpleX store and the attachments: owner only.
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir).map_err(io)?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.open(&path).map_err(io)?;
    Ok((path, file))
}

impl StoreLock {
    /// Takes the exclusive lock on `dir`, creating the directory if needed.
    ///
    /// # Errors
    /// [`LockError::Busy`] when another host holds it.
    pub fn acquire(dir: &Path) -> Result<Self, LockError> {
        let (path, file) = open(dir)?;
        match file.try_lock() {
            Ok(()) => Ok(Self { _file: file }),
            Err(TryLockError::WouldBlock) => Err(LockError::Busy(dir.to_owned())),
            Err(TryLockError::Error(source)) => Err(LockError::Io { path, source }),
        }
    }

    /// Whether some process holds the lock on `dir` right now (for `zaun-host status`).
    #[must_use]
    pub fn is_held(dir: &Path) -> bool {
        if !dir.join(LOCK_FILE).exists() {
            return false;
        }
        match open(dir) {
            Ok((_, file)) => matches!(file.try_lock(), Err(TryLockError::WouldBlock)),
            Err(_) => false,
        }
    }
}

/// What [`state`] found at a lock file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockState {
    /// There is no lock file: nothing has run on this store yet.
    Absent,
    /// The file exists and no process holds it.
    Free,
    /// A process holds it.
    Held,
}

/// Whether some process holds the lock file at `path` (for `zaun-host doctor`). Unlike
/// [`StoreLock::is_held`] it opens the file read-only, never creates it or its directory,
/// and reports I/O errors. It tells by taking a shared lock for an instant, so a host started
/// in that same instant can be refused as busy.
///
/// # Errors
/// An I/O error opening or locking the file.
pub fn state(path: &Path) -> std::io::Result<LockState> {
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(LockState::Absent),
        Err(e) => return Err(e),
    };
    match file.try_lock_shared() {
        Ok(()) => Ok(LockState::Free),
        Err(TryLockError::WouldBlock) => Ok(LockState::Held),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_lock_on_the_same_store_is_refused_until_the_first_drops() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!StoreLock::is_held(dir.path()));
        let first = StoreLock::acquire(dir.path()).unwrap();
        assert!(matches!(
            StoreLock::acquire(dir.path()),
            Err(LockError::Busy(_))
        ));
        assert!(StoreLock::is_held(dir.path()));
        drop(first);
        assert!(!StoreLock::is_held(dir.path()));
        assert!(StoreLock::acquire(dir.path()).is_ok());
    }

    #[test]
    fn the_store_directory_is_made_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("simplex");
        let _held = StoreLock::acquire(&store).unwrap();
        let mode = std::fs::metadata(&store).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
    }

    #[test]
    fn state_reads_without_creating_and_sees_a_holder() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("simplex");
        let path = store.join(LOCK_FILE);
        assert_eq!(state(&path).unwrap(), LockState::Absent);
        assert!(!store.exists(), "state never creates the directory");
        let held = StoreLock::acquire(&store).unwrap();
        assert_eq!(state(&path).unwrap(), LockState::Held);
        drop(held);
        assert_eq!(state(&path).unwrap(), LockState::Free);
        assert!(StoreLock::acquire(&store).is_ok(), "state let go of it");
    }
}
