//! Reading a secret file into a zeroizing buffer, after its checks.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use zeroize::Zeroizing;

use super::checks::{check_owner, check_private};
use super::error::{PrivateFileError, io};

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
