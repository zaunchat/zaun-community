//! `message.send` (§8.5).

use crate::prelude::*;

use super::rules::content;
use crate::command::object::{
    Component, Embed, Mentions, Opaque, check_embeds, check_link_previews,
    check_message_components, component_attachments, flags,
};
use crate::expression::STICKERS_PER_MESSAGE;
use crate::ids::{AttachmentId, ExpressionId};
use crate::limits::{ATTACHMENTS_PER_MESSAGE, E2EE_SEALED_MAX};

/// `message.send` (§8.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Send {
    /// ≤ 4 000 scalars; at least 1 unless the message has an attachment or an embed.
    pub content: String,
    /// Up to 10 embeds from a bot, at most one link preview from a person (`EMBED_LINKS`).
    /// Every picture an embed shows is one of `attachments`; a link preview's `url` is a link
    /// of `content`.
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
    /// Up to 3 distinct stickers of this community (§8.16), shown in this order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sticker_ids: Vec<ExpressionId>,
    /// Components; bot members only (§8.14).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<Component>,
    /// Message flags (§8.14); `EPHEMERAL` only in interaction replies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flags: Option<u32>,
    /// Encrypted channels only (ADR-0023): the MLS application message carrying the
    /// message's content, embeds and file keys, at most [`E2EE_SEALED_MAX`] bytes. With it,
    /// `content` is empty and there are no `embeds` or `components`. Required in an
    /// encrypted channel, refused elsewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sealed: Option<Opaque>,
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

impl Validate for Send {
    fn validate(&self) -> Result<(), BodyError> {
        if let Some(sealed) = &self.sealed {
            check_sealed(sealed, &self.content, self.embeds.is_empty())?;
            if !self.components.is_empty() {
                return Err(BodyError::bad("components", "not in a sealed message"));
            }
        }
        let bits = self.flags.unwrap_or(0);
        if bits & !(flags::SETTABLE & !flags::EPHEMERAL) != 0 {
            return Err(BodyError::bad("flags", "sets a flag a message cannot have"));
        }
        let v2 = bits & flags::IS_COMPONENTS_V2 != 0;
        if v2 && (!self.content.is_empty() || !self.embeds.is_empty()) {
            return Err(BodyError::bad(
                "content",
                "a components V2 message has no content or embeds",
            ));
        }
        check_message_components(&self.components, v2)?;
        for (field, id) in component_attachments(&self.components) {
            if !self.attachments.contains(&id) {
                return Err(BodyError::bad(
                    field,
                    "is not one of the message's attachments",
                ));
            }
        }
        content(
            &self.content,
            self.sealed.is_some()
                || !self.attachments.is_empty()
                || !self.embeds.is_empty()
                || !self.components.is_empty()
                || !self.sticker_ids.is_empty(),
        )?;
        check::count("sticker_ids", self.sticker_ids.len(), STICKERS_PER_MESSAGE)?;
        check::unique("sticker_ids", &self.sticker_ids)?;
        if let Some(mentions) = &self.mentions {
            mentions.check()?;
        }
        check::count(
            "attachments",
            self.attachments.len(),
            ATTACHMENTS_PER_MESSAGE,
        )?;
        check::unique("attachments", &self.attachments)?;
        check_embeds(&self.embeds, Some(&self.attachments))?;
        check_link_previews(&self.content, &self.embeds)
    }
}

/// A sealed body's checks: non-empty, within [`E2EE_SEALED_MAX`], and nothing in clear
/// beside it.
pub(super) fn check_sealed(
    sealed: &Opaque,
    content: &str,
    no_embeds: bool,
) -> Result<(), BodyError> {
    if sealed.is_empty() {
        return Err(BodyError::bad("sealed", "empty"));
    }
    if sealed.len() > E2EE_SEALED_MAX {
        return Err(BodyError::too_large("sealed", E2EE_SEALED_MAX));
    }
    if !content.is_empty() {
        return Err(BodyError::bad(
            "content",
            "must be empty in a sealed message",
        ));
    }
    if !no_embeds {
        return Err(BodyError::bad("embeds", "not in a sealed message"));
    }
    Ok(())
}
