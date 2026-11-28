//! Attachment files at the host (specification §8.5): where they live, how a received file
//! is moved in and measured, and how one is removed. The engine only names files
//! ([`FileRef`]); this module touches the disk.
//!
//! The folder is `<simplex dir>/zaun-attachments/` because `simplex-client` only sends files
//! from inside its own folder. A file's path is `<community b64>/<attachment b64>` below it,
//! derived from ids only, never from a name a member chose.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use zaun_community_engine::transport::FileRef;
use zaun_community_protocol::crypto::Sha3Hasher;
use zaun_community_protocol::ids::AttachmentId;

mod store;
pub use store::Store;

/// The folder name under the SimpleX store.
pub const FOLDER: &str = "zaun-attachments";

/// The attachment folder and the transfers in flight.
#[derive(Debug)]
pub struct Files {
    dir: PathBuf,
    /// Receives the host started: `(friend, chat item)` → the file it becomes.
    receiving: Mutex<HashMap<(i64, i64), FileRef>>,
    /// Downloads the host is sending: `(friend, attachment)` → the file.
    sending: Mutex<HashMap<(i64, AttachmentId), FileRef>>,
}

impl Files {
    /// The attachment folder under `simplex_dir`.
    #[must_use]
    pub fn new(simplex_dir: &Path) -> Self {
        Self {
            dir: simplex_dir.join(FOLDER),
            receiving: Mutex::default(),
            sending: Mutex::default(),
        }
    }

    /// Where `file` lives.
    #[must_use]
    pub fn path(&self, file: FileRef) -> PathBuf {
        self.dir.join(file.relative_path())
    }

    /// Remembers that chat item `item` from `friend` becomes `file`.
    pub fn expect(&self, friend: i64, item: i64, file: FileRef) {
        lock(&self.receiving).insert((friend, item), file);
    }

    /// The file chat item `item` from `friend` becomes, once (`None` if not asked for).
    pub fn arrived(&self, friend: i64, item: i64) -> Option<FileRef> {
        lock(&self.receiving).remove(&(friend, item))
    }

    /// Remembers a download being sent.
    pub fn sending(&self, friend: i64, file: FileRef) {
        lock(&self.sending).insert((friend, file.attachment), file);
    }

    /// The download to `friend` of attachment `id` ended (`None` if not one of ours).
    pub fn sent(&self, friend: i64, id: AttachmentId) -> Option<FileRef> {
        lock(&self.sending).remove(&(friend, id))
    }

    /// Moves a received file from `from` (the client's folder) to `file`'s path, mode 0600,
    /// and measures it: its size and SHA3-256.
    ///
    /// # Errors
    /// I/O errors; the source is removed either way.
    pub fn take_in(&self, from: &Path, file: FileRef) -> io::Result<(u64, [u8; 32])> {
        let to = self.path(file);
        let result = move_into(from, &to).and_then(|()| measure(&to));
        let _ = fs::remove_file(from); // gone after a rename; a copy's source must not stay
        if result.is_err() {
            let _ = fs::remove_file(&to);
        }
        result
    }

    /// Deletes `file`'s bytes; a file already gone is fine.
    ///
    /// # Errors
    /// Other I/O errors.
    pub fn remove(&self, file: FileRef) -> io::Result<()> {
        match fs::remove_file(self.path(file)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            Ok(()) | Err(_) => Ok(()),
        }
    }
}

/// The name `file`'s upload goes under in `simplex-client`, which puts it on the file servers
/// once and sends that one upload to every member who downloads it. Derived from ids only, so
/// a restarted host finds the same upload.
#[must_use]
pub fn upload_name(file: FileRef) -> String {
    format!("zaun/{}", file.relative_path())
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Renames `from` to `to` (a copy when they are on different file systems), creating the
/// parent folders with mode 0700 and leaving the file mode 0600.
fn move_into(from: &Path, to: &Path) -> io::Result<()> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use zaun_community_protocol::crypto::content_hash;
    use zaun_community_protocol::ids::CommunityId;

    fn file() -> FileRef {
        FileRef {
            community: CommunityId::from_bytes([7; 32]),
            attachment: AttachmentId::from_bytes([9; 16]),
        }
    }

    #[test]
    fn a_received_file_moves_in_private_and_measured_and_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let files = Files::new(dir.path());
        let incoming = dir.path().join("files");
        fs::create_dir_all(&incoming).unwrap();
        let from = incoming.join("cat.png");
        fs::write(&from, b"meow").unwrap();
        let (size, hash) = files.take_in(&from, file()).unwrap();
        assert_eq!((size, hash), (4, content_hash(b"meow")));
        assert!(!from.exists());
        let at = files.path(file());
        assert!(at.starts_with(dir.path().join(FOLDER)));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&at).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        files.remove(file()).unwrap();
        assert!(!at.exists());
        files.remove(file()).unwrap();
    }

    #[test]
    fn transfers_are_remembered_once() {
        let files = Files::new(Path::new("/nowhere"));
        files.expect(1, 2, file());
        assert_eq!(files.arrived(1, 2), Some(file()));
        assert_eq!(files.arrived(1, 2), None);
        files.sending(3, file());
        assert_eq!(files.sent(3, file().attachment), Some(file()));
        assert_eq!(files.sent(3, file().attachment), None);
    }
}
