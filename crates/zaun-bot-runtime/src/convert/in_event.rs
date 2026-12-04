//! Incoming events (§9.2). The host hands the runtime the event envelope:
//! `{"type", "channel_id"?, "sequence"?, "timestamp"?, "body"}`.

use serde_json::Value;

use super::Read;
use super::in_message::message;
use super::in_objects::member;
use crate::bindings::zaun::bot::types::{Event, MessageDeleted, RawEvent, Reaction};

/// The WIT event for an envelope; types without a typed case arrive as `other`.
pub(crate) fn event(v: &Value) -> Event {
    let empty = Value::Null;
    let body = v.get("body").unwrap_or(&empty);
    let kind = v.str_of("type");
    let channel_id = v.str_of("channel_id");
    let reaction = || Reaction {
        channel_id: channel_id.clone(),
        message_id: body.str_of("message_id"),
        emoji: body.str_of("emoji"),
        member_id: body.str_of("member_id"),
    };
    let msg = || {
        message(
            body,
            &channel_id,
            v.u64_of("sequence"),
            v.u64_of("timestamp"),
        )
    };
    match kind.as_str() {
        "message.created" => Event::MessageCreated(msg()),
        "message.updated" => Event::MessageUpdated(msg()),
        "message.deleted" => Event::MessageDeleted(MessageDeleted {
            channel_id: channel_id.clone(),
            message_id: body.str_of("message_id"),
        }),
        "reaction.added" => Event::ReactionAdded(reaction()),
        "reaction.removed" => Event::ReactionRemoved(reaction()),
        "member.joined" => Event::MemberJoined(member(body)),
        "member.updated" => Event::MemberUpdated(member(body)),
        "member.left" => Event::MemberLeft(body.str_of("member_id")),
        _ => Event::Other(RawEvent {
            kind,
            json: body.to_string(),
        }),
    }
}
