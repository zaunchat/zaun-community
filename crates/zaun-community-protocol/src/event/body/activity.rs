//! `channel.activity` (§9.2, §10.5): the digest a member that does not view a channel gets
//! instead of that channel's events. A hint only: unread state comes from the cursors, and
//! a lost digest loses nothing.

use crate::prelude::*;

/// `channel.activity`: `{channels: [{channel_id, head_seq, messages?, mentions?}]}`, sorted
/// by channel id.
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
    /// With `activity.counts` (§10.5): the posts (`message.created` by another member) among
    /// the events the member was not sent since the previous digest. Absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub messages: Option<u32>,
    /// With `activity.counts`: how many of those posts mention the member (each was also
    /// pushed in full). Absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mentions: Option<u32>,
}
