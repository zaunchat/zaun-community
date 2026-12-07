//! Messages, mentions, attachments and reaction counts (specification §8.5).

use crate::prelude::*;

use super::{Component, Embed, InteractionMetadata};
use crate::ids::AttachmentId;
use crate::limits::{MEDIA_DIMENSION_MAX, MEDIA_PREVIEW_MAX, MENTION_MEMBERS, MENTION_ROLES};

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
    /// Reaction counts.
    pub reactions: Vec<ReactionCount>,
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

/// Media hints the uploader sets on an attachment (§8.5): its picture or video's size, its
/// length, and a blurred preview (a ThumbHash). The host checks only their bounds; it cannot
/// check them against the bytes (a relay-only file never reaches it), so readers use them only
/// to lay out a placeholder and always use the decoded file's own size once it loads.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaHints {
    /// Width in pixels, 1–16 384; with `height`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// Height in pixels, 1–16 384; with `width`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// A video's or a sound's length, ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u32>,
    /// A ThumbHash of a picture or a video's poster, 1–64 bytes, base64url.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "crate::command::check::opt_bytes"
    )]
    pub preview: Option<Vec<u8>>,
}

impl MediaHints {
    /// Bounds only: dimensions 1–16 384 and given together, a preview of 1–64 bytes.
    ///
    /// # Errors
    /// `BAD_REQUEST` naming the field.
    pub fn check(&self) -> Result<(), BodyError> {
        let dim = |field: &str, v: Option<u32>| match v {
            Some(n) if !(1..=MEDIA_DIMENSION_MAX).contains(&n) => {
                Err(BodyError::bad(field, "1 to 16384 pixels"))
            }
            _ => Ok(()),
        };
        dim("width", self.width)?;
        dim("height", self.height)?;
        if self.width.is_some() != self.height.is_some() {
            return Err(BodyError::bad("height", "width and height come together"));
        }
        if self
            .preview
            .as_ref()
            .is_some_and(|p| p.is_empty() || p.len() > MEDIA_PREVIEW_MAX)
        {
            return Err(BodyError::bad("preview", "1 to 64 bytes"));
        }
        Ok(())
    }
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
