//! `sync.events` (§10.2).

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::command::object::Stream;
use crate::command::{BodyError, Validate, check};
use crate::ids::ChannelId;
use crate::limits::PAGE_LARGE;

/// `sync.events` (§10.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Events {
    /// `member` or `channel` (never `live`).
    pub stream: Stream,
    /// Required for the channel stream, absent for the member stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    /// The client's cursor.
    pub after: u64,
    /// 1–200.
    pub limit: u32,
}

impl Validate for Events {
    fn validate(&self) -> Result<(), BodyError> {
        check::page(self.limit, PAGE_LARGE)?;
        check::json_safe("after", self.after)?;
        match (self.stream, self.channel_id) {
            (Stream::Channel, None) => Err(BodyError::bad(
                "channel_id",
                "required for the channel stream",
            )),
            (Stream::Member, Some(_)) => Err(BodyError::bad(
                "channel_id",
                "not allowed for the member stream",
            )),
            (Stream::Live, _) => Err(BodyError::bad(
                "stream",
                "the live stream is not recoverable",
            )),
            (Stream::Channel, Some(_)) | (Stream::Member, None) => Ok(()),
        }
    }
}

/// `sync.events` response (§10.2), also the `member` part of `sync.resume`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EventsPage {
    /// Event envelopes in sequence order.
    pub events: Vec<Box<RawValue>>,
    /// More events follow.
    pub has_more: bool,
    /// Channel stream only: the member's floor (§10.6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor: Option<u64>,
}

/// One channel of `sync.resume.channels`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelEvents {
    /// The channel.
    pub channel_id: ChannelId,
    /// Event envelopes in sequence order (≤ 50).
    pub events: Vec<Box<RawValue>>,
    /// Continue with `sync.events`.
    pub has_more: bool,
}
