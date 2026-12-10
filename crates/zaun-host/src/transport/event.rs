//! [`TransportEvent`]: what the SimpleX client reports, as the host sees it.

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
    /// A frame message from a friend ([`wire`](super::wire)).
    Frame(i64, String),
    /// A friend was removed by either side.
    Closed(i64),
    /// No relay is reachable (`true`), or one is again (`false`).
    Offline(bool),
    /// A friend's ratchet re-sync moved on (a notice in its chat), in the client's words
    /// (`ok`, `allowed`, `required`, `started`, `agreed`). The client re-syncs by itself.
    RatchetSync(i64, String),
    /// A friend's message did not decrypt (a notice in its chat).
    Undecryptable(i64),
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
    /// The relay took a message of send `handle` (one event per SimpleX message).
    Sent(u64),
    /// Send `handle` could not be delivered: the client gave up on it.
    NotDelivered(u64),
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
