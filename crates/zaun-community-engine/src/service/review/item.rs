//! The [`ReviewItem`] of a held post or edit: what it will publish, and its author's standing
//! in the channel (roles and effective permissions), so a bot can skip whom it chooses.

use zaun_community_protocol::command::object::{Embed, Mentions};
use zaun_community_protocol::ids::MessageId;
use zaun_community_protocol::permissions::Resolved;

use crate::prelude::*;
use crate::repo::attachments::AttachmentRecord;
use crate::review::{ReviewItem, ReviewKind};

/// What a post or edit will publish.
#[derive(Debug)]
pub(crate) struct Draft<'a> {
    /// Post or edit.
    pub kind: ReviewKind,
    /// The post's id to be, or the edited message's.
    pub message_id: MessageId,
    /// The text.
    pub content: &'a str,
    /// The embeds it will show.
    pub embeds: &'a [Embed],
    /// Its files.
    pub files: &'a [AttachmentRecord],
    /// Its stickers.
    pub stickers: &'a [zaun_community_protocol::ids::ExpressionId],
    /// The mentions the host will honour.
    pub mentions: &'a Mentions,
    /// The message it answers.
    pub reply_to: Option<MessageId>,
    /// An edit's text before it.
    pub previous: Option<String>,
}

/// The item `author` (resolved as `chp` in `view`) asks the review bots about.
#[must_use]
pub(crate) fn build(
    author: &Actor,
    view: &ChannelView,
    chp: &Resolved,
    d: Draft<'_>,
) -> ReviewItem {
    ReviewItem {
        kind: d.kind,
        channel_id: view.id(),
        message_id: d.message_id,
        author_id: author.id(),
        author_role_ids: author.roles.iter().map(|r| r.id).collect(),
        author_permissions: chp.effective.bits(),
        content: d.content.to_owned(),
        embeds: d.embeds.to_vec(),
        attachments: d.files.iter().map(AttachmentRecord::object).collect(),
        sticker_ids: d.stickers.to_vec(),
        mentions: d.mentions.clone(),
        reply_to: d.reply_to,
        previous_content: d.previous,
    }
}
