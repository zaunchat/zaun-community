//! Error codes (specification §11). The `envelope` module builds error bodies around these.

use serde::{Deserialize, Serialize};

/// A response error code. Clients branch on this, never on the message text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    BadRequest,
    PayloadTooLarge,
    UnsupportedVersion,
    UnsupportedCommand,
    UnsupportedFeature,
    HelloRequired,
    NotBound,
    WrongCommunity,
    HostNotAuthorized,
    Forbidden,
    PendingApproval,
    Suspended,
    AdmissionClosed,
    NotFound,
    Conflict,
    InvalidSignature,
    InviteInvalid,
    SlowmodeActive,
    RateLimited,
    TimedOut,
    Banned,
    Busy,
    QueryTimeout,
    ResyncRequired,
    /// A review bot refused a member's post or edit (§8.13 "Review"); `reason` says why.
    Blocked,
    /// Encrypted channels (ADR-0023): a commit or sealed message made in an epoch that is not
    /// the group's current one. The client catches up on `e2ee.committed` and tries again.
    EpochStale,
    /// Encrypted channels (ADR-0023): a group member lost access and must be removed before
    /// anything new is sealed. The client commits the removal (`e2ee.roster.get`) first.
    CommitRequired,
    Internal,
}

impl ErrorCode {
    /// Whether a response with this code is stored as the idempotency record (§7.3): every
    /// error except the transient ones, which may be retried with the same `request_id`.
    #[must_use]
    pub const fn is_recorded(self) -> bool {
        !matches!(
            self,
            Self::Busy
                | Self::RateLimited
                | Self::Internal
                | Self::SlowmodeActive
                | Self::EpochStale
                | Self::CommitRequired
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_names() {
        assert_eq!(
            serde_json::to_string(&ErrorCode::SlowmodeActive).unwrap(),
            "\"SLOWMODE_ACTIVE\""
        );
        assert_eq!(
            serde_json::to_string(&ErrorCode::HostNotAuthorized).unwrap(),
            "\"HOST_NOT_AUTHORIZED\""
        );
        assert!(!ErrorCode::Busy.is_recorded());
        assert_eq!(
            serde_json::to_string(&ErrorCode::Blocked).unwrap(),
            "\"BLOCKED\""
        );
        // A blocked send answers its resend the same way (§7.3).
        assert!(ErrorCode::Blocked.is_recorded());
        assert!(ErrorCode::Forbidden.is_recorded());
        // The same search would run out again: a client never retries it on its own.
        assert!(ErrorCode::QueryTimeout.is_recorded());
    }
}
