//! Channel-stream event bodies (§9.2). The channel, sequence and time are envelope fields.

use crate::prelude::*;

use crate::command::object::{
    Attachment, Component, Embed, InteractionMetadata, Mentions, MessageKind, Opaque,
};

/// `message.created` (§7.4, §9.2).
///
/// SPEC: §9.2 says "message object", but the §7.4 example body has only `message_id`,
/// `author_id`, `content`, `reply_to`, `mentions` and `attachments`; `channel_id`,
/// `sequence` and `created_at` are on the envelope, and a new message has no reactions. This
/// type follows §7.4; a host sending the full §8.5 object still parses (extra fields are
/// ignored).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageCreated {
    /// Host-assigned id.
    pub message_id: MessageId,
    /// The author.
    pub author_id: MemberId,
    /// ≤ 4 000 scalars; empty only when the message has an attachment or an embed.
    pub content: String,
    /// Rich embeds; absent when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub embeds: Vec<Embed>,
    /// Components (bots only); absent when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<Component>,
    /// Message flags; absent when 0.
    #[serde(default, skip_serializing_if = "crate::json::is_zero_u32")]
    pub flags: u32,
    /// The interaction this message answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interaction_metadata: Option<Box<InteractionMetadata>>,
    /// The message replied to.
    #[serde(default)]
    pub reply_to: Option<MessageId>,
    /// Who is mentioned (as honoured by the host).
    #[serde(default)]
    pub mentions: Mentions,
    /// Attachments, in the order the author listed them.
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    /// Stickers (§8.16), in the author's order; absent when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sticker_ids: Vec<crate::ids::ExpressionId>,
    /// A system message's kind (§8.5); absent for an ordinary message.
    #[serde(default, skip_serializing_if = "MessageKind::is_default")]
    pub kind: MessageKind,
    /// The message a system message is about; absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<MessageId>,
    /// Encrypted channels (ADR-0023): the MLS application message the author sealed; then
    /// `content` is empty and there are no embeds or components.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sealed: Option<Opaque>,
}

/// `message.updated`: `{message_id, content, embeds?, components?, flags?, mentions?, edited_at}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageUpdated {
    /// The message.
    pub message_id: MessageId,
    /// New content.
    pub content: String,
    /// As in `message.edit`: absent when the edit left the embeds unchanged, else the
    /// message's new embeds (`[]` when the edit removed them all).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embeds: Option<Vec<Embed>>,
    /// As `embeds`, for components.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub components: Option<Vec<Component>>,
    /// The new flags, when they changed (a deferred reply loses `LOADING`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flags: Option<u32>,
    /// As `embeds`, for mentions: the ones the host honoured, absent when the edit left them
    /// unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mentions: Option<Mentions>,
    /// Edit time, ms.
    pub edited_at: u64,
    /// Encrypted channels (ADR-0023): the edited message, sealed; then
    /// `content` is empty and there are no embeds or components.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sealed: Option<Opaque>,
}

/// `message.deleted`: `{message_id}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageDeleted {
    /// The message.
    pub message_id: MessageId,
}

/// `messages.bulk_deleted`: `{message_ids}` (≤ 1 000).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessagesBulkDeleted {
    /// The deleted messages.
    pub message_ids: Vec<MessageId>,
}

/// `reaction.added` and `reaction.removed`: `{message_id, emoji, member_id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionChanged {
    /// The message.
    pub message_id: MessageId,
    /// The emoji.
    pub emoji: String,
    /// Whose reaction.
    pub member_id: MemberId,
}

/// `channel.pins_updated` (§8.5): a message of the channel was pinned or unpinned. Not sent
/// when a deleted or expired message loses its pin: `message.deleted` and
/// `messages.bulk_deleted` say so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PinsUpdated {
    /// The message.
    pub message_id: MessageId,
    /// Pinned now (`true`) or no longer (`false`).
    pub pinned: bool,
    /// When it was pinned, ms; only with `pinned: true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_at: Option<u64>,
    /// Who pinned it; only with `pinned: true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned_by: Option<MemberId>,
}
