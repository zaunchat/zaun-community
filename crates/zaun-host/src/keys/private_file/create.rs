//! [`create`]: a new secret file, mode 0600 from the start.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use super::error::{PrivateFileError, io};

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
