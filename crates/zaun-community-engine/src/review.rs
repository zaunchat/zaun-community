//! Pre-delivery review by hosted bots (specification §8.13 "Review"): the held post or edit
//! the engine hands a review bot ([`crate::bot_policy::BotEffect::Review`]), and the verdict
//! the adapter's runtime brings back ([`crate::transport::Inbound::ReviewVerdict`]).

use serde::Serialize;
use zaun_community_protocol::command::object::{Attachment, Embed, Mentions};
use zaun_community_protocol::ids::{ChannelId, MemberId, MessageId, RoleId};

/// Whether a held message is a new post or an edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewKind {
    /// `message.send`.
    Post,
    /// `message.edit`.
    Edit,
}

/// A held post or edit as a review bot gets it (`on-review` of `zaun:bot@0.4.0`), as JSON
/// for the runtime. It carries what the bot needs to decide, the author's standing included,
/// so skipping moderators is the bot's own choice: the host skips nobody.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReviewItem {
    /// Post or edit.
    pub kind: ReviewKind,
    /// Where.
    pub channel_id: ChannelId,
    /// The new message's id (a post keeps it once published), or the edited message's.
    pub message_id: MessageId,
    /// The author.
    pub author_id: MemberId,
    /// The author's roles, `@everyone` left out.
    pub author_role_ids: Vec<RoleId>,
    /// The author's effective permissions in the channel (permissions.md §3), as bits.
    pub author_permissions: u64,
    /// The text: an edit's new text.
    pub content: String,
    /// The embeds it will show (an edit's new ones, or the kept ones).
    pub embeds: Vec<Embed>,
    /// Its attachments, metadata only.
    pub attachments: Vec<Attachment>,
    /// Its stickers (§8.16), in order; an edit keeps the post's.
    pub sticker_ids: Vec<zaun_community_protocol::ids::ExpressionId>,
    /// The mentions the host will honour.
    pub mentions: Mentions,
    /// The message it answers.
    pub reply_to: Option<MessageId>,
    /// An edit's text before it; `None` for a post.
    pub previous_content: Option<String>,
}

/// A review bot's verdict on one held item, or why there is none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Publish it.
    Allow,
    /// Refuse it with `BLOCKED{reason}` (cut to 200 scalars).
    Block(String),
    /// Publish it and report it to moderators with this reason, the bot as the reporter.
    Flag(String),
    /// The bot could not answer: its call trapped or ran out of time, its queue was full, or
    /// it stopped. The community's `review_failure` decides.
    Unavailable,
}
