//! `reaction.add`, `reaction.remove`, `reaction.list` and `reaction.clear` (§8.5).

use crate::prelude::*;

use crate::limits::REACTIONS_PAGE;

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

/// `reaction.list` (§8.5): who reacted to a message with one emoji, in member-id order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionList {
    /// The message.
    pub message_id: MessageId,
    /// The emoji (as in `reaction.add`; a custom one is matched by id).
    pub emoji: String,
    /// Page start (exclusive): the last member of the previous page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<MemberId>,
    /// 1–100, default 25.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl ReactionList {
    /// The page size asked for, or the default.
    #[must_use]
    pub fn limit_or_default(&self) -> u32 {
        self.limit
            .unwrap_or(u32::try_from(REACTIONS_PAGE).unwrap_or(u32::MAX))
    }
}

impl Validate for ReactionList {
    fn validate(&self) -> Result<(), BodyError> {
        if let Some(limit) = self.limit {
            check::page(limit, PAGE_SMALL)?;
        }
        reaction_emoji(&self.emoji)
    }
}

/// `reaction.list` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionMembers {
    /// The members, in member-id order.
    pub member_ids: Vec<MemberId>,
    /// The `after` of the next page; absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<MemberId>,
}

/// `reaction.clear` (§8.5): removes every reaction of a message, or every one with `emoji`.
/// The response is `{}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionClear {
    /// The message.
    pub message_id: MessageId,
    /// Only this emoji (as in `reaction.add`); absent = all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
}

impl Validate for ReactionClear {
    fn validate(&self) -> Result<(), BodyError> {
        self.emoji.as_deref().map_or(Ok(()), reaction_emoji)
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
