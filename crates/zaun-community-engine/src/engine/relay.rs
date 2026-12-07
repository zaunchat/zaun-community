//! The host's check of a relay-only upload's sender description (specification §8.5). The
//! engine cannot read XFTP descriptions (it never depends on the transport's client), so the
//! host supplies the check, which looks at the description alone, without any network.

/// What a relay-only upload asks the host to take.
#[derive(Debug, Clone, Copy)]
pub struct RelayQuery<'a> {
    /// The XFTP sender description.
    pub description: &'a str,
    /// The file's declared size before encryption.
    pub size: u64,
    /// The host's largest attachment (`max_file_mb`), bytes.
    pub max_bytes: u64,
    /// The XFTP servers the host downloads from (`session.welcome.attachments.file_servers`).
    pub file_servers: &'a [String],
}

/// Why a relay-only upload's description is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayRefusal {
    /// Not a readable sender description of one file (a recipient's, a redirect, damaged).
    Malformed,
    /// A chunk is on a server outside the host's list.
    Server,
    /// Its chunks add up to more than `max_bytes` (or the declared size) can encrypt to.
    TooLarge,
}

/// The check: `Ok` when the host takes the description. Every chunk's every replica must be
/// on one of `file_servers`, and the chunks' total within the encrypted size of both
/// `max_bytes` and the declared `size`.
pub type RelayCheck = fn(&RelayQuery<'_>) -> Result<(), RelayRefusal>;
