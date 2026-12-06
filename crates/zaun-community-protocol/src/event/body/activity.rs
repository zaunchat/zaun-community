//! `channel.activity` (§9.2, §10.5): the digest a member that does not view a channel gets
//! instead of that channel's events. A hint only: unread state comes from the cursors, and
//! a lost digest loses nothing.

use serde::{Deserialize, Serialize};

use crate::ids::ChannelId;

/// `channel.activity`: `{channels: [{channel_id, head_seq}]}`, sorted by channel id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelActivity {
    /// The channels with events the member was not sent, each with its head.
    pub channels: Vec<ActivityEntry>,
}

/// One channel of a [`ChannelActivity`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityEntry {
    /// The channel.
    pub channel_id: ChannelId,
    /// Its latest `channel_seq` when the digest was made.
    pub head_seq: u64,
}
