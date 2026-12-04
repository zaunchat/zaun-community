//! A member's custom status text (`member.status.set`, kept by the host) and the current
//! presences (`presence.list`, live only) (specification §8.3, §10.5).

use serde::{Deserialize, Serialize};

use super::{BodyError, Validate, check};
use crate::event::PresenceSignal;
use crate::limits::ACTIVITY_MAX;

/// `member.status.set`: replaces the actor's custom status. A body with neither `text` nor
/// `emoji` clears it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StatusSet {
    /// 1–128 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// A Unicode emoji.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    /// When the host clears it, ms since the epoch; absent: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<u64>,
}

impl StatusSet {
    /// Whether this clears the status.
    #[must_use]
    pub const fn clears(&self) -> bool {
        self.text.is_none() && self.emoji.is_none()
    }
}

impl Validate for StatusSet {
    fn validate(&self) -> Result<(), BodyError> {
        check::opt_text("text", self.text.as_deref(), (1, ACTIVITY_MAX))?;
        if let Some(e) = &self.emoji {
            check::emoji("emoji", e)?;
        }
        match self.expires_at {
            Some(_) if self.clears() => Err(BodyError::bad("expires_at", "nothing to expire")),
            Some(at) => check::json_safe("expires_at", at),
            None => Ok(()),
        }
    }
}

/// `presence.list`: the presences of the community's connected, visible members.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct List {}

impl Validate for List {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

/// `presence.list` response: one entry per member not `offline` (members missing from the
/// list are offline).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presences {
    /// The presences, as `signal.presence` events carry them.
    pub presences: Vec<PresenceSignal>,
}
