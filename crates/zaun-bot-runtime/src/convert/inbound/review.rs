//! A held post or edit's JSON (the engine's `ReviewItem`) to the WIT `review-item`.

use crate::prelude::*;

use super::objects::{attachment, embed, mentions};
use crate::bindings::zaun::bot::types::{ReviewItem, ReviewKind};

/// The review item `v`.
pub(crate) fn item(v: &Value) -> ReviewItem {
    ReviewItem {
        kind: if v.str_of("kind") == "edit" {
            ReviewKind::Edit
        } else {
            ReviewKind::Post
        },
        channel_id: v.str_of("channel_id"),
        message_id: v.str_of("message_id"),
        author_id: v.str_of("author_id"),
        author_role_ids: v
            .list_of("author_role_ids")
            .iter()
            .filter_map(|r| r.as_str().map(str::to_owned))
            .collect(),
        author_permissions: v.u64_of("author_permissions"),
        content: v.str_of("content"),
        embeds: v.list_of("embeds").iter().map(embed).collect(),
        attachments: v.list_of("attachments").iter().map(attachment).collect(),
        sticker_ids: v
            .list_of("sticker_ids")
            .iter()
            .filter_map(|s| s.as_str().map(str::to_owned))
            .collect(),
        mentions: mentions(v.get("mentions")),
        reply_to: v.opt_str("reply_to"),
        previous_content: v.opt_str("previous_content"),
    }
}
