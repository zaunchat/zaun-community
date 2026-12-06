//! The checks a secret file and its directory must pass: private, and ours.

use std::fs::File;
use std::path::Path;

use super::error::{PrivateFileError, io};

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

/// Fails unless `meta` (of `path`) belongs to this process's effective uid, or the process
/// runs as root (an operator's `sudo zaun-host export`, as hosting.md shows it).
///
/// # Errors
/// [`PrivateFileError::NotOwner`].
pub fn check_owner(path: &Path, meta: &std::fs::Metadata) -> Result<(), PrivateFileError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let me = rustix::process::geteuid().as_raw();
        if meta.uid() != me && me != 0 {
            return Err(PrivateFileError::NotOwner {
                path: path.to_owned(),
                owner: meta.uid(),
                me,
            });
        }
    }
    #[cfg(not(unix))]
    let _ = (path, meta);
    Ok(())
}

/// Fails unless the directory `dir` is closed to group and others (0700 or stricter) and
/// belongs to this user: `run` refuses a data directory where someone else could read the
/// database or swap the files.
///
/// # Errors
/// [`PrivateFileError::DirTooOpen`], [`PrivateFileError::NotOwner`] or an I/O error.
pub fn check_private_dir(dir: &Path) -> Result<(), PrivateFileError> {
    let meta = std::fs::metadata(dir).map_err(io(dir))?;
    check_owner(dir, &meta)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode() & 0o7777;
        if mode & 0o077 != 0 {
            return Err(PrivateFileError::DirTooOpen {
                path: dir.to_owned(),
                mode,
            });
        }
    }
    Ok(())
}
