//! [`Port`]: what the host does to the transport.

use std::path::{Path, PathBuf};

use zaun_community_engine::transport::RelayFile;

use super::{ReceiveError, TransportError};

/// What a relay fetch calls back with: the fetched file's path, or why it failed.
pub type FetchDone = Box<dyn FnOnce(Result<PathBuf, String>) + Send>;

/// What the host does to the transport.
pub trait Port: Send + Sync + 'static {
    /// Accepts the address request `request`.
    ///
    /// # Errors
    /// [`TransportError`] when the client refuses.
    fn accept(&self, request: i64) -> Result<(), TransportError>;

    /// Rejects the address request `request`.
    ///
    /// # Errors
    /// [`TransportError`] when the client refuses.
    fn reject(&self, request: i64) -> Result<(), TransportError>;

    /// Sends the frame message `frame` to `friend`, in order with earlier sends. Returns the
    /// client's handle for the send, which later [`TransportEvent::Failed`](super::TransportEvent::Failed) entries name.
    ///
    /// # Errors
    /// [`TransportError`] when the client refuses at once (closed, too long).
    fn send(&self, friend: i64, frame: &str) -> Result<u64, TransportError>;

    /// Sends the frame messages `frames` to `friend`, in order with earlier sends, in as few
    /// SimpleX messages as they fit (specification §5.4). Returns the handle of the send.
    ///
    /// # Errors
    /// As [`Port::send`].
    fn send_many(&self, friend: i64, frames: &[String]) -> Result<u64, TransportError> {
        let mut last = 0;
        for frame in frames {
            last = self.send(friend, frame)?;
        }
        Ok(last)
    }

    /// Whether the events say when the relay takes each send ([`TransportEvent::Sent`]), so
    /// that a connection's frames can wait for the message on its way and go together.
    ///
    /// [`TransportEvent::Sent`]: super::TransportEvent::Sent
    fn reports_sent(&self) -> bool {
        false
    }

    /// Removes the connection to `friend`, after the sends queued before it.
    ///
    /// # Errors
    /// [`TransportError`] when the client refuses.
    fn remove(&self, friend: i64) -> Result<(), TransportError>;

    /// Connections the transport holds now, connecting ones included.
    fn connections(&self) -> usize;

    /// Friends already connected when the client started, each with its post-quantum state.
    /// `simplex-client` announces only friends new since the start, so the host re-announces
    /// these itself.
    fn ready_friends(&self) -> Vec<(i64, bool)>;

    /// Starts receiving the file of chat item `item` from `friend`.
    ///
    /// # Errors
    /// [`ReceiveError`] when the client refuses.
    fn receive_file(&self, friend: i64, item: i64) -> Result<(), ReceiveError>;

    /// Sends the file at `path` to `friend` with `caption`, from the upload named `upload`:
    /// the bytes go up to the file servers once, and later sends of the same upload reuse
    /// them (the client adds a recipient for each). Returns the send's handle, which a later
    /// [`TransportEvent::Refused`](super::TransportEvent::Refused) names when the client refuses it before any offer.
    ///
    /// # Errors
    /// [`TransportError`] when the client refuses at once.
    fn send_file(
        &self,
        friend: i64,
        upload: &str,
        path: &Path,
        caption: &str,
    ) -> Result<u64, TransportError>;

    /// Takes the upload named `upload` off the file servers and forgets it; one never made is
    /// fine.
    fn drop_upload(&self, upload: &str);

    /// Puts the file at `path` on the file servers as the upload named `upload`, ahead of any
    /// send; an upload of that name still usable or still going up is kept. What became of it
    /// arrives as [`TransportEvent::UploadEnded`](super::TransportEvent::UploadEnded).
    ///
    /// # Errors
    /// [`TransportError`] when the client refuses at once.
    fn prepare_upload(&self, upload: &str, path: &Path) -> Result<(), TransportError>;

    /// Sends a relay-only attachment to `friend` with `caption` from the member's upload: the
    /// client adopts it as `upload` from `relay`'s sender description (named `file_name`,
    /// usable until `relay.expires_at`) and adds the friend a recipient on the file servers.
    /// The host never holds the bytes. Returns the send's handle, as [`Port::send_file`].
    ///
    /// # Errors
    /// [`TransportError`] when the client refuses at once.
    fn send_relay(
        &self,
        friend: i64,
        upload: &str,
        file_name: &str,
        relay: &RelayFile,
        caption: &str,
    ) -> Result<u64, TransportError>;

    /// Takes a relay-only attachment's upload off the file servers: adopted as `upload` from
    /// `relay`, then deleted. A file the servers dropped already is fine.
    fn delete_relay(&self, upload: &str, file_name: &str, relay: &RelayFile);

    /// Forgets the adopted upload `upload` without taking it off the file servers.
    fn forget_relay(&self, upload: &str);

    /// Fetches a relay-only attachment's file into a new file under `work_dir`, adding the
    /// host a recipient of its own, on a thread of its own; `done` gets the file's path. No
    /// more than `relay.size` can encrypt to is fetched.
    fn fetch_relay(&self, relay: &RelayFile, work_dir: &Path, done: FetchDone);
}
