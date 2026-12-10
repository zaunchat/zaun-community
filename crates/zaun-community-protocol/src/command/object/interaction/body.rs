//! The message body of bot replies, follow-ups and edits, and message flags (§8.14).

use crate::prelude::*;

use crate::command::object::{
    Component, Embed, Mentions, check_embeds, check_link_previews, check_message_components,
    check_pictures, component_attachments,
};
use crate::ids::AttachmentId;
use crate::limits::{ATTACHMENTS_PER_MESSAGE, MESSAGE_CONTENT};

/// Message flags (u32, the protocol's values).
pub mod flags {
    /// Embeds are not shown.
    pub const SUPPRESS_EMBEDS: u32 = 4;
    /// Only the invoker sees it; never stored (§8.14).
    pub const EPHEMERAL: u32 = 64;
    /// A deferred reply still loading; set only by the host.
    pub const LOADING: u32 = 128;
    /// Mentions do not notify.
    pub const SUPPRESS_NOTIFICATIONS: u32 = 4_096;
    /// The message is laid out by components only.
    pub const IS_COMPONENTS_V2: u32 = 32_768;
    /// What a sender may set.
    pub const SETTABLE: u32 =
        SUPPRESS_EMBEDS | EPHEMERAL | SUPPRESS_NOTIFICATIONS | IS_COMPONENTS_V2;
}

/// Content, embeds, components, attachments, mentions and flags of a bot's message.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MessageBody {
    /// ≤ 4 000 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// ≤ 10 embeds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embeds: Option<Vec<Embed>>,
    /// Components (§8.14).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub components: Option<Vec<Component>>,
    /// Attachments the bot uploaded to the channel, not yet on a message.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AttachmentId>,
    /// Who to notify.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mentions: Option<Mentions>,
    /// [`flags`] bits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flags: Option<u32>,
}

impl MessageBody {
    /// The flags, 0 when absent.
    #[must_use]
    pub fn flag_bits(&self) -> u32 {
        self.flags.unwrap_or(0)
    }

    /// Whether `EPHEMERAL` is set.
    #[must_use]
    pub fn is_ephemeral(&self) -> bool {
        self.flag_bits() & flags::EPHEMERAL != 0
    }

    /// State-free rules. `whole`: a new message (needs something to show), not an edit.
    ///
    /// # Errors
    /// The first violated rule.
    pub fn check(&self, whole: bool) -> Result<(), BodyError> {
        let bits = self.flag_bits();
        if bits & !flags::SETTABLE != 0 {
            return Err(BodyError::bad("flags", "sets a flag a sender cannot set"));
        }
        // An edit without flags keeps the stored ones, which only the host knows: it re-checks
        // the components against them, so here V2 kinds pass.
        let v2 = bits & flags::IS_COMPONENTS_V2 != 0 || (!whole && self.flags.is_none());
        let content = self.content.as_deref().unwrap_or_default();
        let embeds = self.embeds.as_deref().unwrap_or_default();
        let components = self.components.as_deref().unwrap_or_default();
        if bits & flags::IS_COMPONENTS_V2 != 0 && (!content.is_empty() || !embeds.is_empty()) {
            return Err(BodyError::bad(
                "content",
                "a components V2 message has no content or embeds",
            ));
        }
        let shows = !content.is_empty()
            || !embeds.is_empty()
            || !components.is_empty()
            || !self.attachments.is_empty();
        if whole && !shows {
            return Err(BodyError::bad("content", "the message shows nothing"));
        }
        check::text("content", content, (0, MESSAGE_CONTENT.1))?;
        if let Some(m) = &self.mentions {
            m.check()?;
        }
        check::count(
            "attachments",
            self.attachments.len(),
            ATTACHMENTS_PER_MESSAGE,
        )?;
        check::unique("attachments", &self.attachments)?;
        check_embeds(embeds, None)?;
        check_message_components(components, v2)?;
        if whole {
            check_pictures(embeds, &self.attachments)?;
            check_link_previews(content, embeds)?;
            for (field, id) in component_attachments(components) {
                if !self.attachments.contains(&id) {
                    return Err(BodyError::bad(
                        field,
                        "is not one of the message's attachments",
                    ));
                }
            }
        }
        Ok(())
    }
}
