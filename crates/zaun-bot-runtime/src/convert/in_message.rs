//! Incoming messages and their components. A component kind the WIT cannot hold in that
//! place is dropped (the host validated the message; a bot only reads it).

mod components;

use serde_json::Value;

use super::Read;
use super::in_objects::{attachment, embed, mentions};
use crate::bindings::zaun::bot::types::{InteractionMetadata, Message};

/// A message object (§8.5). `channel_id`, `sequence` and `created_at` may come from the
/// event envelope instead (`message.created`), so they are passed in as fallbacks.
pub(crate) fn message(v: &Value, channel_id: &str, sequence: u64, created_at: u64) -> Message {
    let interaction = v.get("interaction_metadata").map(|m| InteractionMetadata {
        interaction_id: m.str_of("interaction_id"),
        kind: u8::try_from(m.u64_of("type")).unwrap_or_default(),
        name: m.opt_str("name"),
        member_id: m.str_of("member_id"),
    });
    Message {
        message_id: v.str_of("message_id"),
        channel_id: v
            .opt_str("channel_id")
            .unwrap_or_else(|| channel_id.to_owned()),
        sequence: v.opt_u64("sequence").unwrap_or(sequence),
        author_id: v.str_of("author_id"),
        created_at: v.opt_u64("created_at").unwrap_or(created_at),
        edited_at: v.opt_u64("edited_at"),
        content: v.str_of("content"),
        embeds: v.list_of("embeds").iter().map(embed).collect(),
        components: components::top(v.list_of("components")),
        flags: u32::try_from(v.u64_of("flags")).unwrap_or_default(),
        reply_to: v.opt_str("reply_to"),
        mentions: mentions(v.get("mentions")),
        attachments: v.list_of("attachments").iter().map(attachment).collect(),
        interaction,
    }
}
