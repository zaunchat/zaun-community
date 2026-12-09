//! Replacing the binary, and putting the old one back (ADR-0021 §4.4–4.5, §5).
//!
//! Both run with the host stopped and nothing open: [`swap`] right before the `exec` of the
//! new binary, [`roll_back`] at a start, before anything is opened.

use std::path::{Path, PathBuf};

use super::UpdateError;
use super::stage::Staged;
use super::state::{self, Outcome, OutcomeKind, Paths, Pending, Phase};
use super::version::Version;
use crate::layout::Layout;

/// The old binary in `update/previous/`.
const OLD_BINARY: &str = "zaun-host";
/// The databases from before the update, in `update/previous/`.
const BACKUP: &str = "backup";
/// What `update/previous/` is the "before" of.
const INFO: &str = "info.json";

/// `update/previous/info.json`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Previous {
    /// The version `previous/` holds.
    pub version: String,
    /// The version it was replaced by.
    pub replaced_by: String,
    /// Where the binary was.
    pub exe: PathBuf,
}

/// Reads `update/previous/info.json`; `None` when there is no complete `previous/`.
#[must_use]
pub fn previous(paths: &Paths) -> Option<Previous> {
    let dir = paths.previous();
    let info: Previous = state::read(&dir.join(INFO)).ok().flatten()?;
    (dir.join(OLD_BINARY).is_file() && dir.join(BACKUP).join("host.db").is_file()).then_some(info)
}

/// Puts the file `from` at `to` atomically: a copy beside `to` (same filesystem), synced,
/// renamed over it, mode 0755.
fn replace_binary(from: &Path, to: &Path) -> Result<(), UpdateError> {
    let tmp = state::sibling(to, &format!(".update-{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let bytes = std::fs::read(from).map_err(|e| UpdateError::io(from, e))?;
    state::write_bytes(&tmp, &bytes, 0o755)?;
    std::fs::rename(&tmp, to).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        UpdateError::io(to, e)
    })?;
    state::sync_parent(to);
    Ok(())
}

/// Backs up the stopped host's databases and binary into `update/previous/`, then replaces the
/// binary at `exe` with `staged`'s and records `pending.json` (phase `swapped`). The next
/// start of `exe` is the new version's trial.
///
/// # Errors
/// [`UpdateError`]; before the rename nothing has changed but `update/`, and a failure there
/// leaves the old binary in place (and `pending.json` gone).
pub fn swap(
    layout: &Layout,
    staged: &Staged,
    exe: &Path,
    from: Version,
) -> Result<(), UpdateError> {
    let paths = Paths::new(layout);
    paths.create()?;
    let fresh = state::sibling(&paths.previous(), ".new");
    state::remove_dir(&fresh)?;
    state::private_dir(&fresh)?;
    crate::cli::backup::databases(layout, &fresh.join(BACKUP), false)
        .map_err(|e| UpdateError::Backup(e.to_string()))?;
    let old = std::fs::read(exe).map_err(|e| UpdateError::io(exe, e))?;
    state::write_bytes(&fresh.join(OLD_BINARY), &old, 0o755)?;
    let to = staged.version();
    state::write(
        &fresh.join(INFO),
        &Previous {
            version: from.to_string(),
            replaced_by: to.to_string(),
            exe: exe.to_owned(),
        },
    )?;
    state::remove_dir(&paths.previous())?;
    std::fs::rename(&fresh, paths.previous()).map_err(|e| UpdateError::io(&fresh, e))?;
    // Before the rename: a crash between the two leaves the old binary with a pending.json
    // naming itself as `from`, which its start reads as "the swap never happened".
    state::write(
        &paths.pending(),
        &Pending {
            from: from.to_string(),
            to: to.to_string(),
            exe: exe.to_owned(),
            phase: Phase::Swapped,
            detail: String::new(),
        },
    )?;
    if let Err(e) = replace_binary(&staged.binary, exe) {
        let _ = state::remove(&paths.pending());
        return Err(e);
    }
    state::remove_dir(&paths.staged())?;
    Ok(())
}

/// Puts back what `update/previous/` holds: the databases (under a new incarnation when
/// `new_incarnation`, needed once the new version has served) and the binary at the path
/// it came from; records the outcome and skips the version it came from. Returns the binary's
/// path. The host must be stopped; the caller holds nothing open.
///
/// # Errors
/// [`UpdateError`] when there is nothing to roll back to or a step fails.
pub fn roll_back(
    layout: &Layout,
    kind: OutcomeKind,
    detail: &str,
    new_incarnation: bool,
    now_ms: u64,
) -> Result<PathBuf, UpdateError> {
    let paths = Paths::new(layout);
    let prev = previous(&paths).ok_or(UpdateError::NothingToRollBack)?;
    let dir = paths.previous();
    {
        let _lock = crate::lock::StoreLock::acquire(&layout.simplex_dir())
            .map_err(|e| UpdateError::Backup(e.to_string()))?;
        crate::cli::restore::databases(layout, &dir.join(BACKUP), new_incarnation)
            .map_err(|e| UpdateError::Backup(e.to_string()))?;
    }
    replace_binary(&dir.join(OLD_BINARY), &prev.exe)?;
    state::update_state(&paths, |s| {
        if !s.skipped.contains(&prev.replaced_by) {
            s.skipped.push(prev.replaced_by.clone());
        }
        s.last = Some(Outcome {
            kind,
            from: prev.version.clone(),
            to: prev.replaced_by.clone(),
            at_ms: now_ms,
            detail: detail.to_owned(),
        });
    })?;
    state::remove(&paths.pending())?;
    // What was rolled back to is now what runs: there is no "before" left to go back to.
    state::remove_dir(&dir)?;
    Ok(prev.exe)
}
