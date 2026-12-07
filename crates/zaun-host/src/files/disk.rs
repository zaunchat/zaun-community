//! The attachment bytes on disk: upload names, moving a received file in, measuring it.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use zaun_community_engine::transport::FileRef;
use zaun_community_protocol::crypto::Sha3Hasher;

/// The name `file`'s upload goes under in `simplex-client`, which puts it on the file servers
/// once and sends that one upload to every member who downloads it. Derived from ids only, so
/// a restarted host finds the same upload.
#[must_use]
pub fn upload_name(file: FileRef) -> String {
    format!("zaun/{}", file.relative_path())
}

/// Renames `from` to `to` (a copy when they are on different file systems), creating the
/// parent folders with mode 0700 and leaving the file mode 0600.
pub(super) fn move_into(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(parent) = to.parent() {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(parent)?;
    }
    if fs::rename(from, to).is_err() {
        fs::copy(from, to)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(to, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

/// Moves `from` to `to` (mode 0600) and measures it; the source never stays, and a failed
/// move leaves nothing at `to`.
///
/// # Errors
/// I/O errors.
pub fn take_in_path(from: &Path, to: &Path) -> io::Result<(u64, [u8; 32])> {
    let result = move_into(from, to).and_then(|()| measure(to));
    let _ = fs::remove_file(from); // gone after a rename; a copy's source must not stay
    if result.is_err() {
        let _ = fs::remove_file(to);
    }
    result
}

/// The size and SHA3-256 of the file at `path`, read in 64 KiB pieces.
///
/// # Errors
/// I/O errors.
pub fn measure(path: &Path) -> io::Result<(u64, [u8; 32])> {
    let mut file = File::open(path)?;
    let mut hasher = Sha3Hasher::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        size += n as u64;
    }
    Ok((size, hasher.finalize()))
}
