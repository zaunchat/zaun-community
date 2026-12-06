//! [`PrivateFileError`]: why a secret file could not be created or read.

use std::path::{Path, PathBuf};

/// A secret file could not be created or read.
#[derive(Debug, thiserror::Error)]
pub enum PrivateFileError {
    /// The file already exists; it is never overwritten.
    #[error("{0} already exists; refusing to overwrite it")]
    Exists(PathBuf),
    /// The file is readable or writable by group or others.
    #[error("{path} has mode {mode:o}; it must be 0600 or stricter (chmod 600 {path})")]
    TooOpen {
        /// The file.
        path: PathBuf,
        /// Its permission bits.
        mode: u32,
    },
    /// The file has the wrong size.
    #[error("{path} must be {expected} bytes or fewer, not {actual}")]
    Size {
        /// The file.
        path: PathBuf,
        /// The largest size accepted.
        expected: usize,
        /// Its size.
        actual: u64,
    },
    /// The path is a symbolic link where the file itself is required.
    #[error("{0} is a symbolic link; it must be the file itself")]
    Link(PathBuf),
    /// The file or directory belongs to another user than the one running zaun-host.
    #[error(
        "{path} belongs to uid {owner}, not to uid {me} running this zaun-host: run it as the \
         user that owns the data directory"
    )]
    NotOwner {
        /// The file.
        path: PathBuf,
        /// Its owner.
        owner: u32,
        /// The effective uid of this process.
        me: u32,
    },
    /// The directory is open to group or others.
    #[error("{path} has mode {mode:o}; it must be 0700 (chmod 700 {path})")]
    DirTooOpen {
        /// The directory.
        path: PathBuf,
        /// Its permission bits.
        mode: u32,
    },
    /// An I/O error.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The cause.
        source: std::io::Error,
    },
}

pub(super) fn io(path: &Path) -> impl FnOnce(std::io::Error) -> PrivateFileError + '_ {
    move |source| PrivateFileError::Io {
        path: path.to_owned(),
        source,
    }
}
