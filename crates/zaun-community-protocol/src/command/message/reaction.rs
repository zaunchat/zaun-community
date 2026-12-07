//! `reaction.add` and `reaction.remove` (§8.5).

use crate::prelude::*;

/// `reaction.add` (§8.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionAdd {
    /// The message.
    pub message_id: MessageId,
    /// ≤ 64 bytes: a Unicode emoji sequence, or one of the community's custom emoji as
    /// `<:name:id>` (§8.16).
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

impl Validate for ReactionAdd {
    fn validate(&self) -> Result<(), BodyError> {
        reaction_emoji(&self.emoji)
    }
}

impl Validate for ReactionRemove {
    fn validate(&self) -> Result<(), BodyError> {
        reaction_emoji(&self.emoji)
    }
}

/// A reaction's emoji: a custom emoji reference (`<:name:id>`, `<a:name:id>`, §8.16) or a
/// Unicode emoji. The host checks that a custom one is this community's.
fn reaction_emoji(value: &str) -> Result<(), BodyError> {
    if value.len() <= crate::limits::EMOJI_MAX_BYTES
        && crate::expression::EmojiRef::parse(value).is_some()
    {
        return Ok(());
    }
    check::emoji("emoji", value)
}
