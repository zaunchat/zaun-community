//! Incoming events (§9.2). The host hands the runtime the event envelope:
//! `{"type", "channel_id"?, "sequence"?, "timestamp"?, "body"}`; `bot.ready` is the host's own.

use crate::prelude::*;

use std::collections::HashSet;

use super::message::message;
use super::objects::{channel, ids, member, role};
use crate::bindings::zaun::bot::types::{
    CommunityProfile, Event, MemberRoles, MemberTimeout, MessageDeleted, MessageEvent,
    MessageUpdate, MessagesDeleted, Presence, RawEvent, Reaction, Ready, Typing,
};

/// The WIT events for an envelope: [`event`], except that a `signal.presence` list
/// (§10.5) becomes one `presence-updated` per entry. `newest`: the bot was built against
/// 0.5.0, so the cases 0.5.0 added are used (older bots get those events as `other`, and no
/// `before` on an edit).
pub(crate) fn events(v: &Value, dms: &HashSet<String>, newest: bool) -> Vec<Event> {
    let list = v
        .get("body")
        .and_then(|b| b.get("presences"))
        .and_then(Value::as_array)
        .filter(|_| v.get("type").and_then(Value::as_str) == Some("signal.presence"));
    match list {
        Some(list) => list
            .iter()
            .map(|p| Event::PresenceUpdated(presence(p)))
            .collect(),
        None => vec![event(v, dms, newest)],
    }
}

/// One presence entry `{member_id, status, activity?}`.
fn presence(p: &Value) -> Presence {
    Presence {
        member_id: p.str_of("member_id"),
        status: p.get("status").map(|s| s.str_of("t")).unwrap_or_default(),
        activity: p
            .get("activity")
            .and_then(crate::imports::presence::activity_in),
    }
}

/// The WIT event for an envelope; types without a typed case arrive as `other`. `dms` holds
/// the bot's DM channel ids, for `is-dm`; `newest` as in [`events`].
pub(crate) fn event(v: &Value, dms: &HashSet<String>, newest: bool) -> Event {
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
    let msg = || MessageEvent {
        message: message(
            body,
            &channel_id,
            v.u64_of("sequence"),
            v.u64_of("timestamp"),
        ),
        is_dm: dms.contains(&channel_id),
    };
    let channel_body = || channel(body.get("channel").unwrap_or(body));
    if newest && let Some(e) = super::moderation::event(v, &kind, body) {
        return e;
    }
    match kind.as_str() {
        "bot.ready" => Event::Ready(Ready {
            bot_id: body.str_of("bot_id"),
            member_id: body.str_of("member_id"),
            community_id: body.str_of("community_id"),
        }),
        // A system message ("pinned a message", §8.5 `kind`) has no text a bot reads as a
        // message: it arrives as `other`, until the WIT has a case for it.
        "message.created" if body.get("kind").is_some_and(|k| !k.is_null()) => {
            Event::Other(RawEvent {
                kind: kind.clone(),
                json: body.to_string(),
            })
        }
        "message.created" => Event::MessageCreated(msg()),
        "message.updated" => {
            let MessageEvent { message, is_dm } = msg();
            Event::MessageUpdated(MessageUpdate {
                message,
                is_dm,
                before: body.opt_str("before").filter(|_| newest),
            })
        }
        "message.deleted" => Event::MessageDeleted(MessageDeleted {
            channel_id: channel_id.clone(),
            message_id: body.str_of("message_id"),
        }),
        "messages.bulk_deleted" => Event::MessagesBulkDeleted(MessagesDeleted {
            channel_id: channel_id.clone(),
            message_ids: ids(body, "message_ids"),
        }),
        "reaction.added" => Event::ReactionAdded(reaction()),
        "reaction.removed" => Event::ReactionRemoved(reaction()),
        "member.joined" => Event::MemberJoined(member(body)),
        "member.updated" => Event::MemberUpdated(member(body)),
        "member.left" => Event::MemberLeft(body.str_of("member_id")),
        "member.removed" => Event::MemberRemoved(
            body.get("reason")
                .map(|r| r.str_of("t"))
                .unwrap_or_default(),
        ),
        "member.roles_updated" => Event::MemberRolesUpdated(MemberRoles {
            member_id: body.str_of("member_id"),
            role_ids: ids(body, "role_ids"),
        }),
        "member.timed_out" => Event::MemberTimedOut(MemberTimeout {
            member_id: body.str_of("member_id"),
            until: body.opt_u64("until"),
        }),
        "channel.created" => Event::ChannelCreated(channel_body()),
        "channel.updated" => Event::ChannelUpdated(channel_body()),
        "channel.deleted" => Event::ChannelDeleted(body.str_of("channel_id")),
        "role.created" => Event::RoleCreated(role(body)),
        "role.updated" => Event::RoleUpdated(role(body)),
        "role.deleted" => Event::RoleDeleted(body.str_of("role_id")),
        // An empty typing list (everyone stopped) is no start: bots get none.
        "signal.typing" if ids(body, "member_ids").is_empty() && body.u64_of("count") == 0 => {
            Event::Other(RawEvent {
                kind: kind.clone(),
                json: body.to_string(),
            })
        }
        "signal.typing" => Event::TypingStarted(Typing {
            channel_id: body.str_of("channel_id"),
            member_ids: ids(body, "member_ids"),
        }),
        "signal.presence" => Event::PresenceUpdated(presence(
            body.get("presences").and_then(|l| l.get(0)).unwrap_or(body),
        )),
        "community.updated" => Event::CommunityUpdated(CommunityProfile {
            system_channel_id: body.opt_str("system_channel_id"),
            default_slowmode_s: u32::try_from(body.u64_of("default_slowmode_s")).unwrap_or(0),
        }),
        "command.updated" => Event::CommandUpdated(body.str_of("bot_id")),
        "dm.created" => Event::DmCreated(channel(body)),
        "dm.closed" => Event::DmClosed(body.str_of("channel_id")),
        _ => Event::Other(RawEvent {
            kind,
            json: body.to_string(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn typed_cases_and_dm_flag() {
        let dms: HashSet<String> = ["D".to_owned()].into_iter().collect();
        let msg = |ch: &str| {
            json!({"type": "message.created", "channel_id": ch, "sequence": 1, "timestamp": 2,
                "body": {"message_id": "M", "author_id": "A", "content": "hi"}})
        };
        assert!(matches!(event(&msg("D"), &dms, true), Event::MessageCreated(m) if m.is_dm));
        assert!(matches!(event(&msg("C"), &dms, true), Event::MessageCreated(m) if !m.is_dm));
        let ready = json!({"type": "bot.ready",
            "body": {"bot_id": "B", "member_id": "X", "community_id": "Y"}});
        assert!(matches!(event(&ready, &dms, true), Event::Ready(r) if r.member_id == "X"));
        let typing = json!({"type": "signal.typing",
            "body": {"channel_id": "C", "member_ids": ["A"]}});
        assert!(
            matches!(event(&typing, &dms, true), Event::TypingStarted(t) if t.member_ids == ["A"])
        );
        // The host's empty list (everyone stopped) is no typing start.
        let stopped = json!({"type": "signal.typing",
            "body": {"channel_id": "C", "typing_seq": 9}});
        assert!(
            matches!(event(&stopped, &dms, true), Event::Other(r) if r.kind == "signal.typing")
        );
        let dm = json!({"type": "dm.created", "body": {"channel_id": "D", "name": "dm",
            "kind": {"t": "dm"}, "participants": ["A", "B"], "position": 0}});
        assert!(matches!(
            event(&dm, &dms, true),
            Event::DmCreated(c) if c.kind == "dm" && c.participants.len() == 2
        ));
        let presence = json!({"type": "signal.presence", "body": {"presences": [
            {"member_id": "A", "status": {"t": "online"}},
            {"member_id": "B", "status": {"t": "offline"}}]}});
        let got = events(&presence, &dms, true);
        assert_eq!(got.len(), 2);
        assert!(
            matches!(&got[1], Event::PresenceUpdated(p) if p.member_id == "B" && p.status == "offline")
        );
        assert_eq!(events(&msg("C"), &dms, true).len(), 1);
        // A pin notice is no message to a bot (§8.5 `kind`), nor is the pin event typed.
        let notice = json!({"type": "message.created", "channel_id": "C", "sequence": 2,
            "body": {"message_id": "N", "author_id": "A", "content": "", "kind": "pin",
                "reference": "M"}});
        assert!(
            matches!(event(&notice, &dms, true), Event::Other(r) if r.kind == "message.created")
        );
        let pins = json!({"type": "channel.pins_updated", "channel_id": "C",
            "body": {"message_id": "M", "pinned": true}});
        assert!(
            matches!(event(&pins, &dms, true), Event::Other(r) if r.kind == "channel.pins_updated")
        );
        let unknown = json!({"type": "voice.keys", "body": {}});
        assert!(matches!(event(&unknown, &dms, true), Event::Other(r) if r.kind == "voice.keys"));
    }

    #[test]
    fn a_channel_carries_its_retention() {
        let dms = HashSet::new();
        let updated = |retention: Value| {
            json!({"type": "channel.updated", "body": {"channel_id": "C", "name": "logs",
                "kind": {"t": "text"}, "position": 1, "retention": retention}})
        };
        let limited = updated(json!({"max_age_s": 86_400, "max_count": null}));
        let Event::ChannelUpdated(c) = event(&limited, &dms, true) else {
            panic!("a channel event");
        };
        let r = c.retention.expect("a retention");
        assert_eq!((r.max_age_s, r.max_count), (Some(86_400), None));
        for none in [json!(null), json!({"max_age_s": null, "max_count": null})] {
            let Event::ChannelUpdated(c) = event(&updated(none), &dms, true) else {
                panic!("a channel event");
            };
            assert!(c.retention.is_none());
        }
    }
}
