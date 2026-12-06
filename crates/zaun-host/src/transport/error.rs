//! Why a transport action failed.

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
