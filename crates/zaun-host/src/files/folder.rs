//! [`Files`]: the attachment folder and the transfers in flight.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::{Mutex, PoisonError};

use zaun_community_engine::clock::{Clock, SystemClock};
use zaun_community_engine::transport::FileRef;

use super::disk::take_in_path;
use super::prepare::Prepares;
use super::sending::Sending;

/// The folder name under the SimpleX store.
pub const FOLDER: &str = "zaun-attachments";

/// The attachment folder and the transfers in flight.
pub struct Files {
    pub(super) dir: PathBuf,
    /// Receives the host started: `(friend, chat item)` → the file it becomes.
    pub(super) receiving: Mutex<HashMap<(i64, i64), FileRef>>,
    /// Downloads the host is sending.
    pub(super) sending: Mutex<Sending>,
    /// Uploads started before any download ([`Prepares`]).
    pub(super) prepares: Mutex<Prepares>,
    /// Times the prepares.
    pub(super) clock: Arc<dyn Clock>,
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

    /// Runs `f` on the prepares, with the time, under their lock: what `f` does on the
    /// transport is ordered with every other change to them.
    pub fn with_prepares<R>(&self, f: impl FnOnce(&mut Prepares, u64) -> R) -> R {
        let now = self.clock.now_ms();
        f(&mut lock(&self.prepares), now)
    }

    /// Moves a received file from `from` (the client's folder) to `file`'s path, mode 0600,
    /// and measures it: its size and SHA3-256.
    ///
    /// # Errors
    /// I/O errors; the source is removed either way.
    pub fn take_in(&self, from: &Path, file: FileRef) -> io::Result<(u64, [u8; 32])> {
        take_in_path(from, &self.path(file))
    }

    /// Where relay-only files the host keeps are fetched to before they move in.
    #[must_use]
    pub fn fetch_dir(&self) -> PathBuf {
        self.dir.join(".relay-fetch")
    }

    /// Removes what fetches left behind (at start, when none runs); none there is fine.
    pub fn clear_fetches(&self) {
        let _ = fs::remove_dir_all(self.fetch_dir());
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

pub(super) fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
