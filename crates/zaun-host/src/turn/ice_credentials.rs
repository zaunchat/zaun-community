//! The TURN credentials file (`[voice] ice_credentials_file`, `hosting.md`, "Voice"). It is
//! read at start, where a bad file stops the host, and again whenever `voice.join` hands ICE
//! servers out, so a timer can rewrite short-lived credentials without a restart.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use zaun_community_engine::IceCredentialSource;

use crate::config::IceCredentials;
use crate::keys::private_file::{self, PrivateFileError};
use crate::prelude::*;

/// Largest TURN credentials file.
const ICE_CREDENTIALS_MAX: usize = 4_096;

const BAD_CREDENTIALS: HostError = HostError::Invalid(
    "voice.ice_credentials_file must hold username = \"...\" and credential = \"...\"",
);

/// Reads the file: mode 0600 or stricter, `username = "…"` and `credential = "…"`. Errors
/// name the file and its mode, never its contents.
pub(crate) fn read(path: &Path) -> Result<IceCredentials, HostError> {
    let bytes = private_file::read(path, ICE_CREDENTIALS_MAX).map_err(HostError::IceCredentials)?;
    let text = std::str::from_utf8(&bytes).map_err(|_| BAD_CREDENTIALS)?;
    IceCredentials::parse(text).ok_or(BAD_CREDENTIALS)
}

/// Tells a rewritten file from the one last read: its size, modification time and inode (a
/// file replaced by a rename is a new inode).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: Option<SystemTime>,
    inode: u64,
}

impl Stamp {
    fn of(path: &Path) -> Result<Self, HostError> {
        let meta = std::fs::metadata(path).map_err(|source| {
            HostError::IceCredentials(PrivateFileError::Io {
                path: path.to_owned(),
                source,
            })
        })?;
        #[cfg(unix)]
        let inode = std::os::unix::fs::MetadataExt::ino(&meta);
        #[cfg(not(unix))]
        let inode = 0;
        Ok(Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            inode,
        })
    }
}

/// The credentials file, re-read when its stamp changes. A failed re-read (the file half
/// written, too open, malformed or gone) keeps the last good credentials and logs one warning
/// until a read succeeds again.
pub(crate) struct CredentialsFile {
    path: PathBuf,
    log: Logger,
    state: RefCell<State>,
}

struct State {
    /// The file as last read successfully. Only a successful read moves it, so a file that
    /// failed is read again on the next hand-out (a `chmod 600` changes no stamp).
    stamp: Stamp,
    good: IceCredentials,
    /// Whether the last read failed: one warning per run of failures.
    failing: bool,
}

impl std::fmt::Debug for CredentialsFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CredentialsFile")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

impl CredentialsFile {
    /// Reads `path` now.
    ///
    /// # Errors
    /// [`HostError`] when the file is missing, unsafe or malformed, as at start.
    pub(crate) fn open(path: PathBuf, log: Logger) -> Result<Self, HostError> {
        let stamp = Stamp::of(&path)?;
        let good = read(&path)?;
        Ok(Self {
            path,
            log,
            state: RefCell::new(State {
                stamp,
                good,
                failing: false,
            }),
        })
    }

    /// Re-reads the file if it changed. Returns the warning to log: the first failure of a
    /// run, never the file's contents.
    fn refresh(&self) -> Option<String> {
        let mut state = self.state.borrow_mut();
        let read = Stamp::of(&self.path).and_then(|stamp| {
            if stamp == state.stamp {
                return Ok(None);
            }
            read(&self.path).map(|good| Some((stamp, good)))
        });
        match read {
            Ok(fresh) => {
                if let Some((stamp, good)) = fresh {
                    state.stamp = stamp;
                    state.good = good;
                }
                state.failing = false;
                None
            }
            Err(e) => {
                let first = !state.failing;
                state.failing = true;
                first.then(|| e.to_string())
            }
        }
    }

    fn credentials(&self) -> (String, String) {
        let state = self.state.borrow();
        (state.good.username.clone(), state.good.credential.clone())
    }
}

impl IceCredentialSource for CredentialsFile {
    fn current(&self) -> Option<(String, String)> {
        if let Some(why) = self.refresh() {
            self.log.warn(format_args!(
                "{why}; voice keeps handing out the last good TURN credentials"
            ));
        }
        Some(self.credentials())
    }
}

#[cfg(test)]
#[path = "ice_credentials_tests.rs"]
mod tests;
