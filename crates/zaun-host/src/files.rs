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
use std::sync::Arc;
use std::sync::{Mutex, PoisonError};

use zaun_community_engine::clock::{Clock, SystemClock};
use zaun_community_engine::transport::FileRef;
use zaun_community_protocol::crypto::Sha3Hasher;
use zaun_community_protocol::ids::AttachmentId;

mod prepare;
mod store;
pub use prepare::Prepares;
pub use store::Store;

/// The folder name under the SimpleX store.
pub const FOLDER: &str = "zaun-attachments";

/// The attachment folder and the transfers in flight.
pub struct Files {
    dir: PathBuf,
    /// Receives the host started: `(friend, chat item)` → the file it becomes.
    receiving: Mutex<HashMap<(i64, i64), FileRef>>,
    /// Downloads the host is sending.
    sending: Mutex<Sending>,
    /// Uploads started before any download ([`Prepares`]).
    prepares: Mutex<Prepares>,
    /// Times the prepares.
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for Files {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Files")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

impl Files {
    /// The attachment folder under `simplex_dir`.
    #[must_use]
    pub fn new(simplex_dir: &Path) -> Self {
        Self {
            dir: simplex_dir.join(FOLDER),
            receiving: Mutex::default(),
            sending: Mutex::default(),
            prepares: Mutex::default(),
            clock: Arc::new(SystemClock),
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
        lock(&self.sending)
            .files
            .insert((friend, file.attachment), (file, None));
    }

    /// The client took the download to `friend` of `file` as send `handle`. `true` when the
    /// client refused that send already ([`Files::refused`] came first): the download ended.
    pub fn sent_as(&self, friend: i64, file: FileRef, handle: u64) -> bool {
        let mut s = lock(&self.sending);
        if let Some(at) = s.refused.iter().position(|h| *h == handle) {
            s.refused.remove(at);
            s.files.remove(&(friend, file.attachment));
            return true;
        }
        if let Some(entry) = s.files.get_mut(&(friend, file.attachment)) {
            entry.1 = Some(handle);
        }
        false
    }

    /// The client refused send `handle`: the download it carried ended without an offer, as
    /// `(friend, file)`. `None` when no download is known by that handle yet (it is kept for
    /// [`Files::sent_as`]) or it was a frame send.
    pub fn refused(&self, handle: u64) -> Option<(i64, FileRef)> {
        let mut s = lock(&self.sending);
        let key = s
            .files
            .iter()
            .find(|(_, (_, h))| *h == Some(handle))
            .map(|(k, _)| *k);
        let Some(key) = key else {
            if s.refused.len() >= EARLY_REFUSALS {
                s.refused.pop_front();
            }
            s.refused.push_back(handle);
            return None;
        };
        s.files.remove(&key).map(|(file, _)| (key.0, file))
    }

    /// The download to `friend` of attachment `id` ended (`None` if not one of ours).
    pub fn sent(&self, friend: i64, id: AttachmentId) -> Option<FileRef> {
        lock(&self.sending)
            .files
            .remove(&(friend, id))
            .map(|(f, _)| f)
    }

    /// Asks to prepare `file`'s upload; returns the files whose upload starts now.
    pub fn prepare(&self, file: FileRef) -> Vec<FileRef> {
        lock(&self.prepares).add(file, self.clock.now_ms())
    }

    /// The upload `name` ended; returns the files whose upload starts now.
    pub fn upload_ended(&self, name: &str) -> Vec<FileRef> {
        lock(&self.prepares).ended(name, self.clock.now_ms())
    }

    /// `file` is being removed: no prepare for it; returns the files whose upload starts now.
    pub fn unprepare(&self, file: FileRef) -> Vec<FileRef> {
        lock(&self.prepares).forget(file, self.clock.now_ms())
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

/// Refused send handles kept until the send they name is recorded (the client may refuse a
/// send before [`Files::sent_as`] runs); frame sends' refusals pass through here too.
const EARLY_REFUSALS: usize = 64;

/// Downloads being sent: `(friend, attachment)` → the file and the client's send handle, once
/// known; and refusals that came before their handle was recorded.
#[derive(Debug, Default)]
struct Sending {
    files: HashMap<(i64, AttachmentId), (FileRef, Option<u64>)>,
    refused: std::collections::VecDeque<u64>,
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

    #[test]
    fn a_refused_download_send_ends_whichever_comes_first() {
        let files = Files::new(Path::new("/nowhere"));
        files.sending(3, file());
        assert!(!files.sent_as(3, file(), 41));
        assert_eq!(files.refused(40), None, "another send");
        assert_eq!(files.refused(41), Some((3, file())));
        assert_eq!(files.sent(3, file().attachment), None);
        // The refusal before the handle is recorded.
        files.sending(3, file());
        assert_eq!(files.refused(42), None);
        assert!(files.sent_as(3, file(), 42));
        assert_eq!(files.sent(3, file().attachment), None);
    }
}
