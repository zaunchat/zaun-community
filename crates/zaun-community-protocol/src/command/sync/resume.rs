//! `sync.resume` (§10.3).

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::events::{ChannelEvents, EventsPage};
use crate::command::object::{ChannelAfter, ChannelFloor, ChannelHead, Resync};
use crate::command::{BodyError, Validate, check};
use crate::ids::ChannelId;
use crate::limits::RESUME_CHANNELS;

/// `sync.resume` (§10.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resume {
    /// The member-stream cursor.
    pub member_after: u64,
    /// ≤ 100 channel cursors, each channel once.
    pub channels: Vec<ChannelAfter>,
}

impl Validate for Resume {
    fn validate(&self) -> Result<(), BodyError> {
        check::json_safe("member_after", self.member_after)?;
        check::count("channels", self.channels.len(), RESUME_CHANNELS)?;
        check::unique("channels", self.channels.iter().map(|c| &c.channel_id))?;
        self.channels
            .iter()
            .try_for_each(|c| check::json_safe("channels", c.after))
    }
}

/// `sync.resume` response (§10.3).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Resumed {
    /// Member-stream events; absent or `null` when replaced by a `resync` entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member: Option<EventsPage>,
    /// Per listed channel.
    #[serde(default)]
    pub channels: Vec<ChannelEvents>,
    /// Streams whose cursor is older than retention.
    #[serde(default)]
    pub resync: Vec<Resync>,
    /// Listed channels the member can no longer view.
    #[serde(default)]
    pub hidden: Vec<ChannelId>,
    /// Viewable channels the client did not list.
    #[serde(default)]
    pub new: Vec<ChannelHead>,
    /// Floors of listed channels.
    #[serde(default)]
    pub floors: Vec<ChannelFloor>,
    /// Appendix A only (experimental); empty otherwise. Kept raw.
    #[serde(default)]
    pub chain_heads: Vec<Value>,
}
