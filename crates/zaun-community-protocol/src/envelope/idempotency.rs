//! Request correlation and idempotency (§7.3).

use std::fmt;

use serde_json::value::RawValue;
use sha3::{Digest, Sha3_256};

use super::ResponseEnvelope;
use crate::b64;
use crate::ids::{CommunityId, MemberId, RequestId};

/// Whether a command `type` is mutating, hence idempotent and recorded (§7.3): every command
/// except `session.hello`, `*.get`, `*.list`, `message.history`, `message.search`,
/// `channel.pins`, `member.permissions`, `audit.list`,
/// `member.bans`, `membership.pending`, `invite.uses`, `community.rotations`, `attachment.download`,
/// `expression.fetch`, `voice.join`, `voice.signal`, `voice.keys`, `voice.keys.request`, `sync.*`
/// and `signal.*`.
/// `voice.signal`, `voice.keys` and `voice.keys.request` change nothing at the host: they are
/// relayed live, and a retry is relayed again. `voice.join` starts a stay that lasts only while its connection does: a stored
/// reply would hand a retry a stay that has ended, and TURN credentials that expire, so a
/// retry joins again.
#[must_use]
pub fn is_mutating(kind: &str) -> bool {
    let read_only = matches!(
        kind,
        "session.hello"
            | "message.history"
            | "message.search"
            | "channel.pins"
            | "audit.list"
            | "member.bans"
            | "membership.pending"
            | "invite.uses"
            | "community.rotations"
            | "attachment.download"
            | "expression.fetch"
            | "bot.logs"
            | "member.permissions"
            | "voice.join"
            | "voice.signal"
            | "voice.keys"
            | "voice.keys.request"
    ) || kind.ends_with(".get")
        || kind.ends_with(".list")
        || kind.starts_with("sync.")
        || kind.starts_with("signal.");
    !read_only
}

/// Whether `response` is stored in the idempotency record (§7.3); see
/// [`ResponseEnvelope::is_recorded`].
#[must_use]
pub fn is_recorded(response: &ResponseEnvelope) -> bool {
    response.is_recorded()
}

/// The key an idempotency record is stored under (§7.3). `C` is the host's opaque connection
/// id, used only for unbound connections.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum IdempotencyKey<C> {
    /// A bound connection: `(community_id, member_id, request_id)`.
    Bound {
        /// The binding's community.
        community_id: CommunityId,
        /// The binding's member.
        member_id: MemberId,
        /// The command's id.
        request_id: RequestId,
    },
    /// An unbound connection: `(connection, request_id)`.
    Unbound {
        /// The host's connection id.
        connection: C,
        /// The command's id.
        request_id: RequestId,
    },
}

/// SHA3-256 of a command's `body` JSON text **exactly as received** (§7.3): reformatting the
/// same JSON gives a different hash, which is why retries must resend byte-identical bodies.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct BodyHash([u8; 32]);

impl BodyHash {
    /// Hashes a received body.
    #[must_use]
    pub fn of(body: &RawValue) -> Self {
        Self::of_text(body.get())
    }

    /// Hashes body JSON text.
    #[must_use]
    pub fn of_text(text: &str) -> Self {
        Self(Sha3_256::digest(text.as_bytes()).into())
    }

    /// Wraps a stored hash.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// The digest bytes, for storage.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl fmt::Debug for BodyHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BodyHash({})", b64::encode(&self.0))
    }
}

/// What to do with a command whose key matches a stored record (§7.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Replay {
    /// Same `type` and body hash: send the stored response again; execute nothing.
    Resend,
    /// Different `type` or body hash: answer `CONFLICT{reason: "request_id_reused"}`
    /// (`ErrorBody::conflict(Reason::RequestIdReused)`).
    Conflict,
}

/// Compares a retried command with the stored record for its key.
#[must_use]
pub fn replay(stored_kind: &str, stored_hash: &BodyHash, kind: &str, hash: &BodyHash) -> Replay {
    if stored_kind == kind && stored_hash == hash {
        Replay::Resend
    } else {
        Replay::Conflict
    }
}
