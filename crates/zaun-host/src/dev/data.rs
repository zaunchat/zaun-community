//! Where a dev session keeps its throwaway state: a new temporary folder (removed at exit), or
//! `--data D`, which must be new, empty, or one an earlier dev session marked as its own.

use std::path::{Path, PathBuf};

use crate::prelude::*;

/// The file that marks a folder as a dev session's (and nothing else's).
pub const MARKER: &str = ".zaun-dev";

/// What the marker says, for whoever finds the folder.
const MARKER_TEXT: &str = "zaun-host dev: throwaway development state; every run starts afresh \
                           and deletes what an earlier run left here.\n";

/// Files only a real host's data directory holds (dev keeps its keys in memory).
const REAL_HOST_FILES: &[&str] = &["zaun-host.toml", "host.key", "secret.key", "simplex.key"];

/// A dev session's folder.
#[derive(Debug)]
pub enum DataDir {
    /// A temporary folder, deleted when dropped.
    Temp(tempfile::TempDir),
    /// `--data D`, kept.
    Kept(PathBuf),
}

impl DataDir {
    /// The folder.
    #[must_use]
    pub fn path(&self) -> &Path {
        match self {
            Self::Temp(t) => t.path(),
            Self::Kept(p) => p,
        }
    }

    /// A new temporary folder, or `dir` emptied after checking it is a dev folder.
    ///
    /// # Errors
    /// [`HostError::Dev`] for a folder that is not new, empty or marked, or I/O failures.
    pub fn open(dir: Option<&Path>) -> Result<Self, HostError> {
        let Some(dir) = dir else {
            let t = tempfile::Builder::new()
                .prefix("zaun-dev-")
                .tempdir()
                .map_err(|e| io_err("a temporary folder", &e))?;
            std::fs::write(t.path().join(MARKER), MARKER_TEXT)
                .map_err(|e| io_err("the dev marker", &e))?;
            return Ok(Self::Temp(t));
        };
        check(dir)?;
        if dir.exists() {
            for entry in std::fs::read_dir(dir).map_err(|e| io_err("--data", &e))? {
                let path = entry.map_err(|e| io_err("--data", &e))?.path();
                let gone = if path.is_dir() {
                    std::fs::remove_dir_all(&path)
                } else {
                    std::fs::remove_file(&path)
                };
                gone.map_err(|e| io_err("an earlier dev run's files", &e))?;
            }
        }
        std::fs::create_dir_all(dir).map_err(|e| io_err("--data", &e))?;
        std::fs::write(dir.join(MARKER), MARKER_TEXT).map_err(|e| io_err("the dev marker", &e))?;
        Ok(Self::Kept(dir.to_owned()))
    }
}

/// Refuses a `--data` folder that holds anything but an earlier dev session's state: a real
/// host's data directory (or anything else) is never emptied.
///
/// # Errors
/// [`HostError::Dev`] naming why.
pub fn check(dir: &Path) -> Result<(), HostError> {
    if !dir.exists() {
        return Ok(());
    }
    if !dir.is_dir() {
        return Err(refuse(dir, "is not a folder"));
    }
    // A real host's key or configuration: refused even beside a marker.
    if REAL_HOST_FILES.iter().any(|f| dir.join(f).exists()) {
        return Err(refuse(dir, "holds a real host's key or configuration"));
    }
    if dir.join(MARKER).is_file() {
        return Ok(());
    }
    let mut entries = std::fs::read_dir(dir).map_err(|e| io_err("--data", &e))?;
    if entries.next().is_some() {
        return Err(refuse(
            dir,
            "is not empty and is not a dev folder (no .zaun-dev marker); dev never uses a \
             real host's data: give a new or empty folder",
        ));
    }
    Ok(())
}

fn refuse(dir: &Path, why: &str) -> HostError {
    HostError::Dev(format!("--data {}: {why}", dir.display()))
}

fn io_err(what: &str, e: &std::io::Error) -> HostError {
    HostError::Dev(format!("{what}: {e}"))
}
