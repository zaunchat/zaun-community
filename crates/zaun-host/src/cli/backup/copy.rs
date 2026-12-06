//! The file operations of `backup` and `restore`: consistent SQLite copies, private files
//! (mode 0600) and directories (mode 0700), and databases replaced with their `-wal` and
//! `-shm` files.

use std::fs::OpenOptions;
use std::path::{Path, PathBuf};

use crate::error::HostError;

pub(super) fn io(path: &Path) -> impl FnOnce(std::io::Error) -> HostError + '_ {
    move |source| HostError::Io {
        path: path.to_owned(),
        source,
    }
}

/// Makes `dir` with mode 0700 (its parents too, also 0700).
pub(super) fn private_dir(dir: &Path) -> Result<(), HostError> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir).map_err(io(dir))
}

/// Copies `from` to the new file `to` (mode 0600), refusing to overwrite.
pub(super) fn private_copy(from: &Path, to: &Path) -> Result<(), HostError> {
    let mut src = std::fs::File::open(from).map_err(io(from))?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut dst = options.open(to).map_err(io(to))?;
    std::io::copy(&mut src, &mut dst).map_err(io(to))?;
    dst.sync_all().map_err(io(to))
}

/// A consistent copy of the SQLite database `from` into the new file `to` (mode 0600), with
/// `VACUUM INTO`: one read transaction, so writers carry on and the copy is a snapshot; the
/// free pages (deleted rows) are left behind. `in_use`: a process has the database open.
pub(super) fn sqlite_copy(from: &Path, to: &Path, in_use: bool) -> Result<(), HostError> {
    let failed = |e: String| HostError::Io {
        path: from.to_owned(),
        source: std::io::Error::other(e),
    };
    let conn = crate::cli::doctor::sqlite::open_read_only(from, in_use).map_err(failed)?;
    // Made first so the copy is never readable by others, even for a moment; SQLite writes
    // into an empty file.
    crate::keys::private_file::create(to, &[]).map_err(|e| failed(e.to_string()))?;
    let into = to
        .to_str()
        .ok_or_else(|| failed("the path is not UTF-8".into()))?;
    conn.execute("VACUUM INTO ?1", [into])
        .map(|_| ())
        .map_err(|e| failed(format!("VACUUM INTO: {e}")))
}

/// Copies every file under `from` into `to`, keeping the layout (files 0600, dirs 0700).
/// Symbolic links are skipped. Returns how many files it copied.
pub(super) fn tree(from: &Path, to: &Path) -> Result<usize, HostError> {
    private_dir(to)?;
    let mut copied = 0;
    for entry in std::fs::read_dir(from).map_err(io(from))? {
        let entry = entry.map_err(io(from))?;
        let kind = entry.file_type().map_err(io(from))?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copied += tree(&entry.path(), &target)?;
        } else if kind.is_file() {
            private_copy(&entry.path(), &target)?;
            copied += 1;
        }
    }
    Ok(copied)
}

/// `path` with `suffix` appended (`host.db` → `host.db-wal`).
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Removes `path`, and its `-wal`, `-shm` and `-journal` files: an old log replayed over a
/// restored database would corrupt it. Missing files are fine.
pub(super) fn remove_db(path: &Path) -> Result<(), HostError> {
    for p in [
        path.to_owned(),
        with_suffix(path, "-wal"),
        with_suffix(path, "-shm"),
        with_suffix(path, "-journal"),
    ] {
        match std::fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(io(&p)(e)),
            _ => {}
        }
    }
    Ok(())
}

/// Puts the database `from` at `to`, replacing what is there with its logs.
pub(super) fn replace_db(from: &Path, to: &Path) -> Result<(), HostError> {
    remove_db(to)?;
    private_copy(from, to)
}

/// Puts the private file `from` at `to`, replacing what is there.
pub(super) fn replace_file(from: &Path, to: &Path) -> Result<(), HostError> {
    match std::fs::remove_file(to) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(io(to)(e)),
        _ => {}
    }
    if let Some(parent) = to.parent().filter(|p| !p.as_os_str().is_empty()) {
        private_dir(parent)?;
    }
    private_copy(from, to)
}

/// Removes the directory `dir` and everything in it, if it exists.
pub(super) fn remove_tree(dir: &Path) -> Result<(), HostError> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io(dir)(e)),
        _ => Ok(()),
    }
}
