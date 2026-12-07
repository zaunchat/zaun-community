//! What one command comes to: its answer, the changes to apply after commit, and whether it
//! is answered now or held for review.

use zaun_community_protocol::envelope::{CommandEnvelope, ErrorBody, ResponseEnvelope};
use zaun_community_protocol::ids::RequestId;

use crate::service::{LiveEvent, SessionChanges};

/// The response JSON of one command plus what to apply after commit.
pub(crate) struct Reply {
    pub(crate) json: String,
    pub(crate) changes: SessionChanges,
    pub(crate) live: Vec<LiveEvent>,
    /// A transient error (§7.3: not recorded), which the client may retry with the same
    /// `request_id`.
    pub(crate) transient: bool,
    /// Nothing is answered now: the command is held for review, or is a resend of one that is
    /// (§8.13 "Review"); its answer comes once the review bots decided.
    pub(crate) silent: bool,
    /// The command the handler held, to run again after its review.
    pub(crate) held: Option<CommandEnvelope>,
}

impl Reply {
    /// The stored or computed answer `json`, sent as it is.
    pub(crate) fn answer(json: String) -> Self {
        Self {
            json,
            changes: SessionChanges::default(),
            live: Vec::new(),
            transient: false,
            silent: false,
            held: None,
        }
    }

    /// No answer now (a resend of a held command).
    pub(crate) fn silent() -> Self {
        Self {
            silent: true,
            ..Self::answer(String::new())
        }
    }
}

pub(crate) fn error_reply(request_id: RequestId, e: ErrorBody) -> Reply {
    let transient = !e.is_recorded();
    let json =
        serde_json::to_string(&ResponseEnvelope::error(Some(request_id), e)).unwrap_or_default();
    Reply {
        transient,
        ..Reply::answer(json)
    }
}
