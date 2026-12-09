//! What the host keeps about updates, in `<data_dir>/update/` (mode 0700):
//!
//! - `state.json`: the last check, the last outcome, versions skipped after a rollback;
//! - `pending.json`: an update between its swap and a healthy start (ADR-0021 §5);
//! - `staged/`: a verified release waiting to be applied;
//! - `previous/`: the binary and databases from before the last update (`update rollback`);
//! - `apply-request`: `zaun-host update apply` asking the running host to apply `staged/`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::UpdateError;
use crate::layout::Layout;

/// The update folder's files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    dir: PathBuf,
}

impl Paths {
    /// Under `layout`'s data directory.
    #[must_use]
    pub fn new(layout: &Layout) -> Self {
        Self {
            dir: layout.dir().join("update"),
        }
    }

    /// `update/`.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// `update/state.json`.
    #[must_use]
    pub fn state(&self) -> PathBuf {
        self.dir.join("state.json")
    }

    /// `update/pending.json`.
    #[must_use]
    pub fn pending(&self) -> PathBuf {
        self.dir.join("pending.json")
    }

    /// `update/staged/`.
    #[must_use]
    pub fn staged(&self) -> PathBuf {
        self.dir.join("staged")
    }

    /// `update/previous/`.
    #[must_use]
    pub fn previous(&self) -> PathBuf {
        self.dir.join("previous")
    }

    /// `update/apply-request`.
    #[must_use]
    pub fn apply_request(&self) -> PathBuf {
        self.dir.join("apply-request")
    }

    /// Makes `update/` (0700).
    ///
    /// # Errors
    /// [`UpdateError::Io`].
    pub fn create(&self) -> Result<(), UpdateError> {
        private_dir(&self.dir)
    }
}

/// How an update ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeKind {
    /// The new version started healthy.
    Updated,
    /// It did not, and the old version is back.
    RolledBack,
    /// The operator rolled it back (`update rollback`).
    RolledBackByHand,
}

/// The last update's outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    /// What happened.
    pub kind: OutcomeKind,
    /// The version before.
    pub from: String,
    /// The version it went to (or tried to).
    pub to: String,
    /// When, Unix milliseconds.
    pub at_ms: u64,
    /// Why, for a rollback.
    #[serde(default)]
    pub detail: String,
}

/// `state.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// The last check, Unix milliseconds.
    #[serde(default)]
    pub checked_ms: Option<u64>,
    /// The newest version that check saw (whether or not it was taken).
    #[serde(default)]
    pub latest: Option<String>,
    /// Why the last check failed, if it did.
    #[serde(default)]
    pub check_error: Option<String>,
    /// The last update's outcome.
    #[serde(default)]
    pub last: Option<Outcome>,
    /// Versions automatic updates skip: each one was rolled back here.
    #[serde(default)]
    pub skipped: Vec<String>,
}

/// Where an update is between its swap and a healthy start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// The binary was replaced; the new one has not started yet.
    Swapped,
    /// The new one is starting.
    Trial,
    /// It did not come up in time, or failed: roll back at the next start.
    Failed,
}

/// `pending.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    /// The version before.
    pub from: String,
    /// The version after.
    pub to: String,
    /// The binary that was replaced.
    pub exe: PathBuf,
    /// Where it is.
    pub phase: Phase,
    /// Why it failed, once it has.
    #[serde(default)]
    pub detail: String,
}

/// Reads a JSON file; `None` when it does not exist.
///
/// # Errors
/// [`UpdateError::Io`] when it cannot be read or parsed.
pub fn read<T: for<'de> Deserialize<'de>>(path: &Path) -> Result<Option<T>, UpdateError> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|e| UpdateError::io(path, std::io::Error::other(e))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(UpdateError::io(path, e)),
    }
}

/// Writes a JSON file atomically (a temporary file, synced, renamed over it), mode 0600.
///
/// # Errors
/// [`UpdateError::Io`].
pub fn write<T: Serialize>(path: &Path, value: &T) -> Result<(), UpdateError> {
    let mut bytes = serde_json::to_vec_pretty(value)
        .map_err(|e| UpdateError::io(path, std::io::Error::other(e)))?;
    bytes.push(b'\n');
    write_bytes(path, &bytes, 0o600)
}

/// Writes `bytes` to `path` atomically with `mode`.
///
/// # Errors
/// [`UpdateError::Io`].
pub fn write_bytes(path: &Path, bytes: &[u8], mode: u32) -> Result<(), UpdateError> {
    use std::io::Write;
    let tmp = sibling(path, ".tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
    let mut f = options.open(&tmp).map_err(|e| UpdateError::io(&tmp, e))?;
    f.write_all(bytes).map_err(|e| UpdateError::io(&tmp, e))?;
    f.sync_all().map_err(|e| UpdateError::io(&tmp, e))?;
    drop(f);
    std::fs::rename(&tmp, path).map_err(|e| UpdateError::io(path, e))?;
    sync_parent(path);
    Ok(())
}

/// Removes a file; a missing one is fine.
///
/// # Errors
/// [`UpdateError::Io`].
pub fn remove(path: &Path) -> Result<(), UpdateError> {
    match std::fs::remove_file(path) {
        Ok(()) => {
            sync_parent(path);
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(UpdateError::io(path, e)),
    }
}

/// Removes a folder and everything in it; a missing one is fine.
///
/// # Errors
/// [`UpdateError::Io`].
pub fn remove_dir(path: &Path) -> Result<(), UpdateError> {
    match std::fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(UpdateError::io(path, e)),
    }
}

/// Makes `dir` (and its parents) with mode 0700.
///
/// # Errors
/// [`UpdateError::Io`].
pub fn private_dir(dir: &Path) -> Result<(), UpdateError> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir).map_err(|e| UpdateError::io(dir, e))
}

/// `path` with `suffix` added to its file name.
#[must_use]
pub fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Syncs the folder holding `path`, so a rename in it survives a power cut.
pub fn sync_parent(path: &Path) {
    if let Some(dir) = path.parent()
        && let Ok(d) = std::fs::File::open(dir)
    {
        let _ = d.sync_all();
    }
}

/// Reads `state.json` (an unreadable one counts as empty: it only informs).
#[must_use]
pub fn load_state(paths: &Paths) -> State {
    read(&paths.state()).ok().flatten().unwrap_or_default()
}

/// Changes `state.json`.
///
/// # Errors
/// [`UpdateError::Io`].
pub fn update_state(paths: &Paths, f: impl FnOnce(&mut State)) -> Result<(), UpdateError> {
    paths.create()?;
    let mut state = load_state(paths);
    f(&mut state);
    write(&paths.state(), &state)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn state_round_trips_and_files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(&Layout::new(dir.path()));
        assert_eq!(load_state(&paths), State::default());
        update_state(&paths, |s| s.skipped.push("0.9.0".into())).unwrap();
        assert_eq!(load_state(&paths).skipped, ["0.9.0"]);
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(paths.dir()), 0o700);
        assert_eq!(mode(&paths.state()), 0o600);
        let p = Pending {
            from: "0.8.2".into(),
            to: "0.9.0".into(),
            exe: "/x/zaun-host".into(),
            phase: Phase::Swapped,
            detail: String::new(),
        };
        write(&paths.pending(), &p).unwrap();
        assert_eq!(read::<Pending>(&paths.pending()).unwrap(), Some(p));
        remove(&paths.pending()).unwrap();
        remove(&paths.pending()).unwrap();
        assert_eq!(read::<Pending>(&paths.pending()).unwrap(), None);
    }
}
