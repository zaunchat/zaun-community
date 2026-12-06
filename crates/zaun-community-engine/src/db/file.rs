//! Creating the database file with owner-only permissions (`schema.md`, "Files on disk").

use std::path::Path;

use crate::db::DbError;

/// Creates `path` with mode 0600 if it does not exist, then checks that its mode is exactly
/// 0600. An existing file with a wider mode is refused, not silently changed: the operator
/// decides (hosting guide). SQLite gives the `-wal` and `-shm` files the database file's mode.
#[cfg(unix)]
pub(super) fn prepare(path: &Path) -> Result<(), DbError> {
    use std::fs::OpenOptions;
    use std::io::ErrorKind;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    let io = |source| DbError::Io {
        path: path.to_path_buf(),
        source,
    };
    match OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
    {
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        Err(e) => return Err(io(e)),
    }
    let mode = std::fs::metadata(path).map_err(io)?.permissions().mode() & 0o777;
    if mode == 0o600 {
        Ok(())
    } else {
        Err(DbError::InsecureFileMode {
            path: path.to_path_buf(),
            mode,
        })
    }
}

/// Non-Unix platforms have no mode bits; SQLite creates the file.
#[cfg(not(unix))]
pub(super) fn prepare(_path: &Path) -> Result<(), DbError> {
    Ok(())
}
