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
    read_open(path, file, max_len)
}

/// [`read`] for a file that must be the file itself and this user's: a symbolic link is
/// refused without following it (`O_NOFOLLOW`), and so is a file another uid owns. For
/// `host.key`; passphrase files may be links (container secrets) and go through [`read`].
///
/// # Errors
/// [`PrivateFileError::Link`], [`PrivateFileError::NotOwner`], or as [`read`].
pub fn read_owned(path: &Path, max_len: usize) -> Result<Zeroizing<Vec<u8>>, PrivateFileError> {
    #[cfg(unix)]
    let file = {
        use rustix::fs::{Mode, OFlags};
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let fd = rustix::fs::open(path, flags, Mode::empty()).map_err(|e| {
            if e == rustix::io::Errno::LOOP {
                PrivateFileError::Link(path.to_owned())
            } else {
                PrivateFileError::Io {
                    path: path.to_owned(),
                    source: e.into(),
                }
            }
        })?;
        let file = File::from(fd);
        check_owner(path, &file.metadata().map_err(io(path))?)?;
        file
    };
    #[cfg(not(unix))]
    let file = File::open(path).map_err(io(path))?;
    read_open(path, file, max_len)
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

fn read_open(
    path: &Path,
    file: File,
    max_len: usize,
) -> Result<Zeroizing<Vec<u8>>, PrivateFileError> {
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
