//! Message and reaction commands (specification §8.5). All are channel-scoped: the
//! channel is the envelope's `channel_id`.

mod validate;

use serde::{Deserialize, Serialize};

use super::object::{Component, Embed, Mentions, Message};
use crate::ids::{AttachmentId, MemberId, MessageId};

/// `message.send` (§8.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Send {
    /// ≤ 4 000 scalars; at least 1 unless the message has an attachment or an embed.
    pub content: String,
    /// Up to 10 rich embeds (`EMBED_LINKS`). Every picture an embed shows is one of
    /// `attachments`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub embeds: Vec<Embed>,
    /// A message in the same channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<MessageId>,
    /// Who to notify.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mentions: Option<Mentions>,
    /// Up to 10 distinct attachments this member uploaded to this channel and the host
    /// stored (`attachment.upload`), not yet on a message.
    ///
    /// SPEC: written without `?` in §8.5 but absent from the §7.1 example body; it defaults
    /// to empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AttachmentId>,
    /// Components; bot members only (§8.14).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<Component>,
    /// Message flags (§8.14); `EPHEMERAL` only in interaction replies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flags: Option<u32>,
}

/// `message.send` response (§7.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    /// Host-assigned id.
    pub message_id: MessageId,
    /// Its `channel_seq`.
    pub sequence: u64,
    /// Acceptance time, ms.
    pub timestamp: u64,
}

/// `message.edit` (§8.5). Author only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    /// The message.
    pub message_id: MessageId,
    /// ≤ 4 000 scalars; the edited message must still have content, an attachment or an
    /// embed.
    pub content: String,
    /// The message's new embeds (`EMBED_LINKS` unless empty): absent leaves them unchanged,
    /// `[]` removes them all. Their pictures must be attachments already on the message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embeds: Option<Vec<Embed>>,
    /// New components (bots only): absent leaves them unchanged, `[]` removes them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub components: Option<Vec<Component>>,
    /// Who the edited message mentions, by `message.send`'s rules: absent leaves the
    /// mentions unchanged, otherwise they replace them all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mentions: Option<Mentions>,
}

/// `message.edit` and `message.delete` response: the event's `channel_seq`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sequenced {
    /// The `channel_seq` of the resulting event.
    pub sequence: u64,
}

/// `message.delete` (§8.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delete {
    /// The message.
    pub message_id: MessageId,
    /// ≤ 512 scalars (audited when a moderator deletes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `message.history` (§8.5).
///
/// SPEC: the spec does not say how `before` and `after` combine; when both are given this
/// crate requires `after < before`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct History {
    /// Only messages with a lower `channel_seq`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u64>,
    /// Only messages with a higher `channel_seq`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// 1–100.
    pub limit: u32,
}

/// `message.history` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryPage {
    /// Visible, undeleted messages.
    pub messages: Vec<Message>,
    /// More exist in the requested direction.
    pub has_more: bool,
    /// The member's floor in this channel (§10.6).
    pub floor: u64,
}

/// `reaction.add` (§8.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionAdd {
    /// The message.
    pub message_id: MessageId,
    /// ≤ 64 bytes, a Unicode emoji sequence.
    pub emoji: String,
}

/// `reaction.remove` (§8.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionRemove {
    /// The message.
    pub message_id: MessageId,
    /// The emoji.
    pub emoji: String,
    /// Someone else's reaction (needs `MANAGE_MESSAGES`); absent = own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_id: Option<MemberId>,
}
