//! `message.pin`, `message.unpin` and `channel.pins` (§8.5).

use crate::prelude::*;

use crate::command::object::Message;
use crate::limits::PINS_PAGE;

/// `message.pin` (§8.5): pins a message of the envelope's channel. The response is `{}`;
/// pinning a pinned message changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    /// The message.
    pub message_id: MessageId,
}

impl Validate for Pin {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

/// `message.unpin` (§8.5). The response is `{}`; unpinning a message that is not pinned
/// changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unpin {
    /// The message.
    pub message_id: MessageId,
}

impl Validate for Unpin {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

/// `channel.pins` (§8.5): a channel's pinned messages, newest pin first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Pins {
    /// The channel (or on the envelope).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    /// Only pins made before this `pinned_at` (ms, exclusive): the last one of the
    /// previous page. A channel's pins have distinct times.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u64>,
    /// 1–50, default 50.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl Pins {
    /// The page size asked for, or the default.
    #[must_use]
    pub fn limit_or_default(&self) -> u32 {
        self.limit
            .unwrap_or(u32::try_from(PINS_PAGE).unwrap_or(u32::MAX))
    }
}

impl Validate for Pins {
    fn validate(&self) -> Result<(), BodyError> {
        if let Some(limit) = self.limit {
            check::page(limit, PINS_PAGE)?;
        }
        if let Some(before) = self.before {
            check::json_safe("before", before)?;
        }
        Ok(())
    }
}

/// `channel.pins` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinsPage {
    /// Pins the member may read, newest pin first.
    pub pins: Vec<PinnedMessage>,
    /// More pins exist before the last one; the next page starts `before` its `pinned_at`.
    pub has_more: bool,
}

/// One pin of `channel.pins`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinnedMessage {
    /// When it was pinned, ms; distinct within the channel.
    pub pinned_at: u64,
    /// Who pinned it.
    pub pinned_by: MemberId,
    /// The message (`pinned: true`).
    pub message: Message,
}
