//! The transport seam (ADR-0003, ADR-0012).
//!
//! The engine is sans-IO: a transport adapter turns its native events into [`Inbound`] values,
//! feeds them to [`crate::Engine`], and delivers the [`Outbound`] texts the engine returns. The
//! standalone host wraps `simplex-client` this way (`zaun-host`); tests use [`MemoryTransport`].
//!
//! A connection is one authenticated, encrypted pairwise channel to one client (a SimpleX
//! contact). The adapter names it with a stable [`TransportRef`] string; the engine assigns its
//! own connection id.

use std::collections::VecDeque;

use zaun_community_protocol::command::object::UploadFailure;
use zaun_community_protocol::ids::{AttachmentId, CommunityId};
use zeroize::Zeroizing;

/// The adapter's stable name for a connection (for SimpleX: the contact id as text).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TransportRef(pub String);

/// An attachment's file at the host: `<community b64>/<attachment b64>` under the host's
/// attachment folder ([`FileRef::relative_path`]). Never a name a member chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FileRef {
    /// The community.
    pub community: CommunityId,
    /// The attachment.
    pub attachment: AttachmentId,
}

impl FileRef {
    /// `<community b64>/<attachment b64>`: base64url only, so never `..` or a separator
    /// other than the one in the middle.
    #[must_use]
    pub fn relative_path(&self) -> String {
        format!("{}/{}", self.community.to_b64(), self.attachment.to_b64())
    }
}

/// A relay-only attachment's file: the member's upload on the transport's file servers, which
/// the adapter takes over from its sender description (`zaun-relay/<community>/<attachment>`
/// for SimpleX). The description's keys add recipients and delete the file, so it is never
/// printed.
#[derive(Clone, PartialEq, Eq)]
pub struct RelayFile {
    /// The XFTP sender description.
    pub sender: Zeroizing<String>,
    /// The file's size before encryption, as declared.
    pub size: u64,
    /// When the host stops serving it, ms: the adapter's upload is usable until then.
    pub expires_at: u64,
}

impl std::fmt::Debug for RelayFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RelayFile")
            .field("size", &self.size)
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// What a transport reports to the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inbound {
    /// A new pairwise connection finished connecting.
    Opened(TransportRef),
    /// A text message arrived on a connection.
    Text(TransportRef, String),
    /// The connection was removed by either side.
    Closed(TransportRef),
    /// The connection's ratchet has the post-quantum KEM on in both directions (`true`) or no
    /// longer (`false`, a ratchet re-sync): while off, nothing is sent on it (ADR-0017).
    PostQuantum(TransportRef, bool),
    /// A peer offers a file. The engine answers [`Control::ReceiveFile`] only for a pending
    /// upload of that connection's member with this caption and size; it ignores the rest.
    FileOffered {
        /// The connection.
        from: TransportRef,
        /// The adapter's handle for the offer, given back in [`Control::ReceiveFile`].
        offer: String,
        /// The file's caption (`zaun-attachment:<id>` for an attachment).
        caption: String,
        /// The size the offer states.
        size: u64,
    },
    /// A file the engine asked for arrived and is at its [`FileRef`] path; the adapter
    /// measured it.
    FileReceived {
        /// The file.
        file: FileRef,
        /// Its size on disk.
        size: u64,
        /// Its SHA3-256.
        sha3_256: [u8; 32],
    },
    /// A file the engine asked for did not arrive: the transport refused its server, or the
    /// transfer failed or was cancelled.
    FileFailed {
        /// The file.
        file: FileRef,
        /// Why: [`UploadFailure::FileServer`] or [`UploadFailure::Transfer`].
        reason: UploadFailure,
    },
    /// A file sent with [`Control::SendFile`] finished uploading, or failed: its slot is free.
    FileSent {
        /// The connection it went to.
        to: TransportRef,
        /// The file.
        file: FileRef,
    },
    /// The file servers no longer have a relay-only attachment's upload: it expired early.
    RelayGone(FileRef),
    /// A review bot's verdict on a held post or edit
    /// ([`crate::bot_policy::BotEffect::Review`]). A verdict for an item no longer held, or
    /// from a bot it no longer waits for, is dropped.
    ReviewVerdict {
        /// The engine's id of the held item.
        review_id: u64,
        /// The bot that answered.
        bot_id: zaun_community_protocol::ids::BotId,
        /// Its verdict.
        verdict: crate::review::Verdict,
    },
}

/// A text the engine wants delivered on a connection, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outbound {
    /// The connection.
    pub to: TransportRef,
    /// One transport message (a whole frame or one fragment, specification §5).
    pub text: String,
}

/// An engine decision about a connection that the adapter must carry out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    /// Remove the pairwise connection (ban, unbound deadline, rejection), after flushing the
    /// texts queued before this control.
    Close(TransportRef),
    /// Receive the offered file into the [`FileRef`] path, then report
    /// [`Inbound::FileReceived`] or [`Inbound::FileFailed`].
    ReceiveFile {
        /// The connection that offered it.
        from: TransportRef,
        /// The adapter's handle from [`Inbound::FileOffered`].
        offer: String,
        /// Where it goes.
        file: FileRef,
    },
    /// Send the file at the [`FileRef`] path with `caption`, then report
    /// [`Inbound::FileSent`]. A relay-only attachment (`relay`) has no file at the path: the
    /// adapter takes over the member's upload and sends it from the file servers.
    SendFile {
        /// The connection.
        to: TransportRef,
        /// The file.
        file: FileRef,
        /// The caption the receiver matches (`zaun-attachment:<id>`).
        caption: String,
        /// A relay-only attachment's upload.
        relay: Option<RelayFile>,
    },
    /// Take a relay-only attachment's upload off the file servers (its row was deleted).
    DeleteRelay {
        /// The attachment.
        file: FileRef,
        /// Its upload.
        relay: RelayFile,
    },
    /// Forget a relay-only attachment's upload without deleting it (it expired, or the host
    /// now keeps the file): nothing more is sent from it, and the servers drop it in time.
    ForgetRelay(FileRef),
    /// Fetch a relay-only attachment's upload into the [`FileRef`] path, to keep it, then
    /// report [`Inbound::FileReceived`] or [`Inbound::FileFailed`]. Only a file server on the
    /// host's list is contacted, and no more than `relay.size` allows is fetched.
    FetchRelay {
        /// The attachment.
        file: FileRef,
        /// Its upload.
        relay: RelayFile,
    },
    /// Delete the file at the [`FileRef`] path (gone already is fine), and whatever the
    /// adapter made of it on the transport's file servers.
    RemoveFile(FileRef),
    /// A message now carries the file at the [`FileRef`] path: the adapter may put it on the
    /// transport's file servers now, so the first [`Control::SendFile`] of it finds that work
    /// done instead of starting it. Nothing is reported back; dropping it only makes that
    /// first download slower. It names no connection and carries no credential: what each
    /// downloader receives is still made per [`Control::SendFile`], after that member's
    /// `attachment.download` passed its permission checks.
    PrepareFile(FileRef),
    /// Send a custom emoji or sticker image (§8.16) on the connection as a SimpleX file with
    /// `caption`, from the host's one upload of it to the file servers (made by the first
    /// send, made again near the servers' expiry). The image is the expression store's
    /// `community`/`sha3`. Nothing is reported back.
    SendImage {
        /// The connection.
        to: TransportRef,
        /// The community whose image it is.
        community: CommunityId,
        /// Its SHA3-256.
        sha3: [u8; 32],
        /// `zaun-expression:<sha3>`.
        caption: String,
    },
    /// Take an expression image's upload off the file servers: no expression uses it any more.
    DropImage {
        /// The community.
        community: CommunityId,
        /// The image.
        sha3: [u8; 32],
    },
    /// Load or stop a hosted bot (ADR-0019); the adapter's bot runtime carries it out.
    Bot(crate::bot_policy::BotEffect),
}

/// Everything the engine wants the adapter to do after one input.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Effects {
    /// Texts to send, in order.
    pub send: Vec<Outbound>,
    /// Connection controls, applied after `send`.
    pub control: Vec<Control>,
}

impl Effects {
    /// Appends `other`.
    pub fn extend(&mut self, other: Effects) {
        self.send.extend(other.send);
        self.control.extend(other.control);
    }

    /// Whether there is nothing to do.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.send.is_empty() && self.control.is_empty()
    }
}

/// The per-message text budget of the transport, in UTF-8 bytes (framing's `budget`).
///
/// For SimpleX this comes from `simplex_client::limits` in the host; the engine never depends
/// on `simplex-client`.
pub trait TextBudget {
    /// The largest text one transport message may carry.
    fn text_budget(&self) -> usize;
}

/// An in-memory transport for tests: a queue of inbound events and a log of what was sent.
#[derive(Debug, Default)]
pub struct MemoryTransport {
    /// Events waiting to be fed to the engine.
    pub inbound: VecDeque<Inbound>,
    /// Every text the engine sent, in order.
    pub sent: Vec<Outbound>,
    /// Every control the engine issued, in order.
    pub controls: Vec<Control>,
}

impl MemoryTransport {
    /// Records the engine's effects.
    pub fn apply(&mut self, effects: Effects) {
        self.sent.extend(effects.send);
        self.controls.extend(effects.control);
    }

    /// Removes and returns the texts sent to `to`, in order.
    pub fn take_for(&mut self, to: &TransportRef) -> Vec<String> {
        let (mine, rest): (Vec<_>, Vec<_>) = self.sent.drain(..).partition(|o| &o.to == to);
        self.sent = rest;
        mine.into_iter().map(|o| o.text).collect()
    }
}
