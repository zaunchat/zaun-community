//! Ephemeral signals (specification §10.5): commands without responses (`request_id`
//! null), never journaled.
//!
//! SPEC: signals are commands (§7.3, §10.5) but appear in no §8 table.

use serde::{Deserialize, Serialize};

use super::{BodyError, Validate, check};
use crate::ids::ChannelId;
use crate::json::Patch;

pub use crate::limits::ACTIVITY_MAX;

/// A signal has no response. Uninhabited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoResponse {}

/// `signal.typing { channel_id }` (§10.5).
///
/// SPEC: the body names `channel_id`, which a channel-scoped envelope also carries; it is
/// optional here as for the channel commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Typing {
    /// The channel typed in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
}

/// `signal.presence` (§10.5): `{ status?, activity?, viewing? }`, at least one of `status`
/// and `viewing`.
///
/// SPEC: §10.5 writes the body as `{ status, activity? }` and later as
/// `signal.presence { viewing }` (the client says which channel it views). Both forms are
/// accepted, so `status` is optional here; a body with neither `status` nor `viewing` is a
/// bad request. `viewing: null` means "no channel"; `viewing` is never forwarded to other
/// members.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Presence {
    /// The member's presence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<PresenceStatus>,
    /// Free text, ≤ 128 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    /// The channel the client is viewing (typing signals go only to viewers); `null` = none.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub viewing: Patch<ChannelId>,
}

/// Presence status.
///
/// SPEC: the values are never defined. This crate proposes `online`, `idle`, `dnd` and
/// `offline` in the §7 tagged form; unknown values are bad requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "t", content = "c", rename_all = "snake_case")]
pub enum PresenceStatus {
    /// Active.
    Online,
    /// Away.
    Idle,
    /// Do not disturb.
    Dnd,
    /// Invisible or gone.
    Offline,
}

impl Validate for Typing {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for Presence {
    fn validate(&self) -> Result<(), BodyError> {
        if self.status.is_none() && self.viewing.is_keep() {
            return Err(BodyError::bad("body", "needs status or viewing"));
        }
        check::opt_text("activity", self.activity.as_deref(), (0, ACTIVITY_MAX))
    }
}
