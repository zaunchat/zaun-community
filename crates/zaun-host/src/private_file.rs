//! Secret files: created with mode 0600 (never chmod-ed afterwards), refused when readable by
//! group or others, read into zeroizing buffers.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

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
    /// An I/O error.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The cause.
        source: std::io::Error,
    },
}

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> PrivateFileError + '_ {
    move |source| PrivateFileError::Io {
        path: path.to_owned(),
        source,
    }
}

/// Creates `path` with mode 0600 and writes `bytes`; fails if it exists.
///
/// # Errors
/// [`PrivateFileError::Exists`] or an I/O error.
pub fn create(path: &Path, bytes: &[u8]) -> Result<(), PrivateFileError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => PrivateFileError::Exists(path.to_owned()),
        _ => PrivateFileError::Io {
            path: path.to_owned(),
            source: e,
        },
    })?;
    file.write_all(bytes).map_err(io(path))?;
    file.sync_all().map_err(io(path))
}

/// Fails unless `file` (at `path`) is private to its owner.
///
/// # Errors
/// [`PrivateFileError::TooOpen`] when any group or other bit is set.
pub fn check_private(path: &Path, file: &File) -> Result<(), PrivateFileError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = file.metadata().map_err(io(path))?.permissions().mode() & 0o7777;
        if mode & 0o077 != 0 {
            return Err(PrivateFileError::TooOpen {
                path: path.to_owned(),
                mode,
            });
        }
    }
    #[cfg(not(unix))]
    let _ = (path, file);
    Ok(())
}

/// Reads a private file of at most `max_len` bytes into a zeroizing buffer.
///
/// # Errors
/// [`PrivateFileError`] when it is missing, too open or too large.
pub fn read(path: &Path, max_len: usize) -> Result<Zeroizing<Vec<u8>>, PrivateFileError> {
    let file = File::open(path).map_err(io(path))?;
    check_private(path, &file)?;
    let len = file.metadata().map_err(io(path))?.len();
    if len > max_len as u64 {
        return Err(PrivateFileError::Size {
            path: path.to_owned(),
            expected: max_len,
            actual: len,
        });
    }
    // Capacity for the whole file up front, so the buffer never reallocates and leaves an
    // unzeroized copy behind.
    let mut buf = Zeroizing::new(Vec::with_capacity(max_len + 1));
    file.take(max_len as u64)
        .read_to_end(&mut buf)
        .map_err(io(path))?;
    Ok(buf)
}
