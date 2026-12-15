//! Messages, mentions, attachments and reaction counts (specification §8.5).

use crate::prelude::*;

use super::MediaHints;
use super::{Component, Embed, InteractionMetadata};
use crate::ids::AttachmentId;
use crate::limits::{MENTION_MEMBERS, MENTION_ROLES};

/// A stored message as returned by `message.history` (§8.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    /// Host-assigned id.
    pub message_id: MessageId,
    /// The channel.
    pub channel_id: ChannelId,
    /// Its `channel_seq`.
    pub sequence: u64,
    /// The author, from the connection binding.
    pub author_id: MemberId,
    /// Acceptance time, ms.
    pub created_at: u64,
    /// Last edit time, ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited_at: Option<u64>,
    /// ≤ 4 000 scalars; empty only when the message has an attachment or an embed.
    pub content: String,
    /// Rich embeds, in the author's order; absent when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub embeds: Vec<Embed>,
    /// Components (bots only, §8.14); absent when none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<Component>,
    /// Message flags (§8.14); absent when 0.
    #[serde(default, skip_serializing_if = "crate::json::is_zero_u32")]
    pub flags: u32,
    /// The interaction this message answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interaction_metadata: Option<Box<InteractionMetadata>>,
    /// The message replied to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<MessageId>,
    /// Who is mentioned.
    pub mentions: Mentions,
    /// Attachments, in the order the author listed them.
    pub attachments: Vec<Attachment>,
    /// Stickers (§8.16), in the author's order; absent when none. An id the catalogue no
    /// longer has is a deleted sticker, shown as a placeholder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sticker_ids: Vec<crate::ids::ExpressionId>,
    /// Reaction counts.
    pub reactions: Vec<ReactionCount>,
    /// A system message's kind; absent for an ordinary message.
    #[serde(default, skip_serializing_if = "MessageKind::is_default")]
    pub kind: MessageKind,
    /// The message a system message is about (for `pin`, the pinned message); absent
    /// otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<MessageId>,
    /// The message is pinned in its channel (§8.5 `message.pin`); absent when not.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// Encrypted channels (ADR-0023): the MLS application message the author sealed (the
    /// latest edit's); then `content` is empty and there are no embeds or components.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sealed: Option<super::Opaque>,
}

/// `kind` of a message (§8.5): an ordinary message, or one the host posts on a member's
/// behalf to tell the channel what it did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
    /// Written by its author (never on the wire: `kind` is then absent).
    #[default]
    Default,
    /// "Pinned a message": its author pinned the message `reference` names. Empty
    /// `content`; it cannot be edited or pinned.
    Pin,
}

impl MessageKind {
    /// Whether this is [`MessageKind::Default`], which is not written.
    #[must_use]
    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub const fn is_default(&self) -> bool {
        matches!(self, Self::Default)
    }

    /// The stored form: `None` for an ordinary message.
    #[must_use]
    pub const fn as_stored(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Pin => Some("pin"),
        }
    }

    /// From the stored form; an unknown text reads as an ordinary message.
    #[must_use]
    pub fn from_stored(s: Option<&str>) -> Self {
        match s {
            Some("pin") => Self::Pin,
            _ => Self::Default,
        }
    }
}

/// `mentions: {everyone, members, roles}` (§8.5).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Mentions {
    /// `@everyone` was mentioned.
    pub everyone: bool,
    /// Mentioned members, ≤ 50.
    pub members: Vec<MemberId>,
    /// Mentioned roles, ≤ 20.
    pub roles: Vec<RoleId>,
}

impl Mentions {
    /// ≤ 50 members, ≤ 20 roles (§12), no repeats.
    ///
    /// SPEC: the spec does not say whether repeats are allowed; they are rejected so the
    /// counts mean distinct mentions.
    pub(crate) fn check(&self) -> Result<(), BodyError> {
        check::count("mentions.members", self.members.len(), MENTION_MEMBERS)?;
        check::count("mentions.roles", self.roles.len(), MENTION_ROLES)?;
        check::unique("mentions.members", &self.members)?;
        check::unique("mentions.roles", &self.roles)
    }
}

/// An attachment record (§8.5): what a message carries, and what `attachment.download`
/// and `attachment.updated` answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    /// Host-assigned id.
    pub attachment_id: AttachmentId,
    /// File name.
    pub name: String,
    /// Size in bytes.
    pub size: u64,
    /// MIME type.
    pub mime: String,
    /// `SHA3-256` of the bytes, base64url.
    #[serde(with = "crate::b64::bytes")]
    pub sha3_256: Vec<u8>,
    /// Whether the file can still be downloaded, and how the host holds it.
    pub availability: Availability,
    /// A relay-only attachment's end, ms: `relay` until then, `expired` after. Absent for
    /// a kept one, which never expires.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<u64>,
    /// Why an upload never became available (`failed`), or why keeping a relay-only one
    /// failed (`relay`, in the keeper's `attachment.updated` only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<UploadFailure>,
    /// What the uploader said of the picture, video or sound: hints only.
    #[serde(flatten)]
    pub media: MediaHints,
}

/// `availability` (§8.5). SPEC: a plain string, as written in the spec.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    /// Kept: the host holds the bytes, and the file never expires.
    Stored,
    /// Relay-only: the file is on the XFTP servers, and the host holds only its sender
    /// description, until `expires_at`.
    Relay,
    /// A relay-only file whose `expires_at` passed: the host forgot its keys.
    Expired,
    /// Removed by moderation or the author.
    Removed,
    /// The upload never reached the host, or arrived different from its declaration; the
    /// attachment is gone and `failure` says why (only in `attachment.updated`).
    Failed,
}

/// `failure` of an upload (§8.5): why the host does not hold it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UploadFailure {
    /// The file went to an XFTP server the host does not download from. A member uploads
    /// only to the servers `session.welcome.attachments.file_servers` lists.
    FileServer,
    /// The host's download failed or was cancelled.
    Transfer,
    /// The bytes that arrived differ in size or SHA3-256 from the declaration.
    Mismatch,
    /// No file arrived before `expires_at`.
    NotReceived,
}

/// `reactions: [{emoji, count, me}]` (§8.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionCount {
    /// The emoji.
    pub emoji: String,
    /// How many members reacted with it.
    pub count: u32,
    /// Whether the viewer is one of them.
    pub me: bool,
}
