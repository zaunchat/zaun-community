//! The text prefixes of protocol messages (specification §5).

/// Prefix of a whole-envelope message.
pub const WHOLE_PREFIX: &str = "zaun:1:";
/// Prefix of a fragment message.
pub const FRAGMENT_PREFIX: &str = "zaun:1f:";
/// Prefix shared by every protocol message; text without it is not a protocol message (§5.3).
pub const PROTOCOL_PREFIX: &str = "zaun:";
/// Length of an encoded [`FragId`](super::FragId) (8 bytes, base64url without padding).
pub const FRAG_ID_CHARS: usize = 11;
