//! `message.edit` (§8.5).

use crate::prelude::*;

use super::rules::content;
use super::send::check_sealed;
use crate::command::object::{
    Component, Embed, Mentions, Opaque, check_embeds, check_link_previews, check_message_components,
};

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
    /// Encrypted channels only (ADR-0023): the edited message, sealed, as in
    /// `message.send`. With it `content` is empty and `embeds` and `components` are absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sealed: Option<Opaque>,
}

/// `message.edit` and `message.delete` response: the event's `channel_seq`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sequenced {
    /// The `channel_seq` of the resulting event.
    pub sequence: u64,
}

impl Validate for Edit {
    /// Whether an empty `content` leaves the message with an attachment or an embed depends
    /// on the stored message; the host checks that.
    fn validate(&self) -> Result<(), BodyError> {
        if let Some(sealed) = &self.sealed {
            check_sealed(sealed, &self.content, self.embeds.is_none())?;
            if self.components.is_some() {
                return Err(BodyError::bad("components", "not in a sealed message"));
            }
        }
        content(&self.content, true)?;
        if let Some(mentions) = &self.mentions {
            mentions.check()?;
        }
        if let Some(components) = &self.components {
            // V1 or V2 depends on the stored flags; the host re-checks with them.
            check_message_components(components, true)?;
        }
        match &self.embeds {
            Some(embeds) => {
                check_embeds(embeds, None)?;
                check_link_previews(&self.content, embeds)
            }
            // The stored embeds are the host's to check against the new content.
            None => Ok(()),
        }
    }
}
