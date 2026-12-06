//! The host's side of the transport seam: what the SimpleX client reports, reduced to the few
//! events the engine cares about, and the few actions the host takes on the client.
//!
//! [`SimplexTransport`] implements both over `simplex_client::Client`. Tests drive the same
//! runtime with a fake [`Port`] and a plain iterator of [`TransportEvent`]s, because
//! `simplex_client::Event` values cannot be built outside that crate.
//!
//! # What the transport guarantees (ADR-0003, ADR-0017)
//!
//! - Frames travel as application data ([`wire`]): neither side keeps a chat item for them.
//!   A text from an ordinary SimpleX user is still kept by the client as a chat item, but it
//!   never reaches the engine.
//! - Every connection the engine hears of has the post-quantum ratchet on in both directions
//!   (`Friend.pq`, as negotiated). The reader closes any other and drops its frames.
//! - Delivery to the engine is at-least-once from the relay but not guaranteed end to end:
//!   the client's event queue holds 1024 events and drops the oldest when full. The protocol's
//!   request ids and cursors repair both.
//! - Attachment bytes travel as ordinary SimpleX files (XFTP) on the same connections, with
//!   the caption `zaun-attachment:<id>`. The host receives only files the engine asked for
//!   and keeps them under `<simplex dir>/zaun-attachments/` ([`files`](crate::files)).
//! - Address requests are answered by the host (the connection cap), not by the client's
//!   auto-accept; the client keeps at most 50 pending requests and rejects the oldest.

mod simplex;
pub mod wire;

pub use simplex::{SimplexTransport, classify};

/// A `simplex-client` event as the host sees it. Ids are `simplex-client` friend or request
/// ids; a friend id is the [`TransportRef`](zaun_community_engine::transport::TransportRef).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportEvent {
    /// Someone asked to connect through the host's address (a request id).
    Request(i64),
    /// A friend finished connecting; `true` when its ratchet has the post-quantum KEM on in
    /// both directions.
    Opened(i64, bool),
    /// A connected friend changed; its post-quantum state now.
    Changed(i64, bool),
    /// A frame message from a friend ([`wire`]).
    Frame(i64, String),
    /// A friend was removed by either side.
    Closed(i64),
    /// No relay is reachable (`true`), or one is again (`false`).
    Offline(bool),
    /// The client refused a request after accepting it, or a send was refused or not
    /// delivered (kind and code only, no free text).
    Failed(String),
    /// A friend offers a file (`item` is its chat item), with its caption and stated size.
    FileOffered {
        /// The friend.
        friend: i64,
        /// The chat item that carries the file.
        item: i64,
        /// Its caption.
        caption: String,
        /// The size the offer states.
        size: u64,
    },
    /// A file the host asked to receive arrived at `path` (inside the client's folder).
    FileArrived {
        /// The friend.
        friend: i64,
        /// The chat item.
        item: i64,
        /// Where the client put it.
        path: std::path::PathBuf,
    },
    /// A file the host was receiving failed or was cancelled.
    FileFailed {
        /// The friend.
        friend: i64,
        /// The chat item.
        item: i64,
    },
    /// A file the host sent finished uploading, or failed.
    FileSendEnded {
        /// The friend.
        friend: i64,
        /// The caption it was sent with.
        caption: String,
    },
    /// The upload named `name` stopped going up: it is up, failed or was deleted.
    UploadEnded {
        /// The upload's name.
        name: String,
        /// How it ended.
        end: UploadEnd,
    },
    /// The client refused send `handle` after taking it (kind and code only): for a file
    /// send, before anything reached the friend.
    Refused {
        /// The send's handle.
        handle: u64,
        /// The refusal's code.
        code: String,
    },
    /// The client's engine stopped.
    Exited,
    /// Anything else (texts, groups, receipts, other files, the user's own messages).
    Ignored,
}

/// How an upload ended ([`TransportEvent::UploadEnded`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadEnd {
    /// It is on the file servers.
    Up,
    /// It did not go up, or the servers no longer have it (the client's reason).
    Failed(String),
    /// The host deleted it.
    Deleted,
}

/// A transport action failed (no message content, keys or links in it).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct TransportError(pub String);

/// Why the transport would not receive a file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReceiveError {
    /// The file is on an XFTP server outside the client's list; the client never fetches
    /// from one (that would show the host's address to a server nobody chose).
    #[error("the file is on a server the host does not download from")]
    UnknownServer,
    /// Any other refusal.
    #[error(transparent)]
    Failed(#[from] TransportError),
}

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
    /// client's handle for the send, which later [`TransportEvent::Failed`] entries name.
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
    /// [`TransportEvent::Refused`] names when the client refuses it before any offer.
    ///
    /// # Errors
    /// [`TransportError`] when the client refuses at once.
    fn send_file(
        &self,
        friend: i64,
        upload: &str,
        path: &std::path::Path,
        caption: &str,
    ) -> Result<u64, TransportError>;

    /// Takes the upload named `upload` off the file servers and forgets it; one never made is
    /// fine.
    fn drop_upload(&self, upload: &str);

    /// Puts the file at `path` on the file servers as the upload named `upload`, ahead of any
    /// send; an upload of that name still usable or still going up is kept. What became of it
    /// arrives as [`TransportEvent::UploadEnded`].
    ///
    /// # Errors
    /// [`TransportError`] when the client refuses at once.
    fn prepare_upload(&self, upload: &str, path: &std::path::Path) -> Result<(), TransportError>;
}
