//! Ephemeral signals (specification §10.5): commands without responses (`request_id`
//! null), never journaled.
//!
//! SPEC: signals are commands (§7.3, §10.5) but appear in no §8 table.

use crate::prelude::*;

use super::object::Activity;
use super::{BodyError, Validate};

pub use crate::limits::ACTIVITY_MAX;

/// A signal has no response. Uninhabited.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoResponse {}

/// `signal.typing { channel_id, stopped? }` (§10.5): a start (or a refresh, every 3 s while
/// typing goes on), or with `stopped` a stop (the draft emptied, the message was sent, the
/// composer lost focus).
///
/// SPEC: the body names `channel_id`, which a channel-scoped envelope also carries; it is
/// optional here as for the channel commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Typing {
    /// The channel typed in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    /// The member stopped typing: the host drops it from the channel's list at once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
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
    /// What the member is doing (absent: nothing). Dropped when `status` is `invisible`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<Activity>,
    /// The channel the client is viewing (typing signals go only to viewers); `null` = none.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub viewing: Patch<ChannelId>,
}

/// Presence status (§10.5), in the §7 tagged form. A client sends `online`, `idle`, `dnd` or
/// `invisible` (`offline` from a client means `invisible`); others only ever see `online`,
/// `idle`, `dnd` and `offline` (invisible members and members without a connection).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "t", content = "c", rename_all = "snake_case")]
pub enum PresenceStatus {
    /// Active.
    Online,
    /// Away.
    Idle,
    /// Do not disturb.
    Dnd,
    /// Shown as offline to everyone else, while connected.
    Invisible,
    /// Not connected (or invisible, as others see it).
    Offline,
}

impl PresenceStatus {
    /// How others see it: `invisible` (and a client's `offline`) is `offline`.
    #[must_use]
    pub const fn public(self) -> Self {
        match self {
            Self::Invisible | Self::Offline => Self::Offline,
            other => other,
        }
    }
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
        self.activity.as_ref().map_or(Ok(()), Activity::check)
    }
}
