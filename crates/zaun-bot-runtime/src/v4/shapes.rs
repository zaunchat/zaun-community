//! `event` and `member` as 0.3.0 and 0.4.0 have them: `message-updated` with
//! `message-event`, none of the cases 0.5.0 added, members without their custom status.
//! Every other record inside is the 0.5.0 Rust type (wasmtime checks shapes, not types).

use serde_json::json;
use wasmtime::component::{ComponentType, Lower};

use crate::bindings::zaun::bot::types::{self as t, Channel, Role};

/// `member` before 0.5.0: without `status-text` and `status-emoji` (0.2.0 to 0.4.0).
#[derive(ComponentType, Lower, Debug, Clone)]
#[component(record)]
pub(crate) struct Member {
    #[component(name = "member-id")]
    member_id: String,
    #[component(name = "display-name")]
    display_name: String,
    #[component(name = "role-ids")]
    role_ids: Vec<String>,
    #[component(name = "joined-at")]
    joined_at: u64,
    #[component(name = "bot-id")]
    bot_id: Option<String>,
    #[component(name = "voice-channel")]
    voice_channel: Option<String>,
}

pub(crate) fn member(m: t::Member) -> Member {
    Member {
        member_id: m.member_id,
        display_name: m.display_name,
        role_ids: m.role_ids,
        joined_at: m.joined_at,
        bot_id: m.bot_id,
        voice_channel: m.voice_channel,
    }
}

pub(crate) fn members(list: Vec<t::Member>) -> Vec<Member> {
    list.into_iter().map(member).collect()
}

/// `event` before 0.5.0.
#[derive(ComponentType, Lower, Debug, Clone)]
#[component(variant)]
pub(crate) enum Event {
    #[component(name = "ready")]
    Ready(t::Ready),
    #[component(name = "message-created")]
    MessageCreated(t::MessageEvent),
    #[component(name = "message-updated")]
    MessageUpdated(t::MessageEvent),
    #[component(name = "message-deleted")]
    MessageDeleted(t::MessageDeleted),
    #[component(name = "messages-bulk-deleted")]
    MessagesBulkDeleted(t::MessagesDeleted),
    #[component(name = "reaction-added")]
    ReactionAdded(t::Reaction),
    #[component(name = "reaction-removed")]
    ReactionRemoved(t::Reaction),
    #[component(name = "member-joined")]
    MemberJoined(Member),
    #[component(name = "member-updated")]
    MemberUpdated(Member),
    #[component(name = "member-left")]
    MemberLeft(String),
    #[component(name = "member-removed")]
    MemberRemoved(String),
    #[component(name = "member-roles-updated")]
    MemberRolesUpdated(t::MemberRoles),
    #[component(name = "member-timed-out")]
    MemberTimedOut(t::MemberTimeout),
    #[component(name = "channel-created")]
    ChannelCreated(Channel),
    #[component(name = "channel-updated")]
    ChannelUpdated(Channel),
    #[component(name = "channel-deleted")]
    ChannelDeleted(String),
    #[component(name = "role-created")]
    RoleCreated(Role),
    #[component(name = "role-updated")]
    RoleUpdated(Role),
    #[component(name = "role-deleted")]
    RoleDeleted(String),
    #[component(name = "typing-started")]
    TypingStarted(t::Typing),
    #[component(name = "presence-updated")]
    PresenceUpdated(t::Presence),
    #[component(name = "community-updated")]
    CommunityUpdated(t::CommunityProfile),
    #[component(name = "command-updated")]
    CommandUpdated(String),
    #[component(name = "dm-created")]
    DmCreated(Channel),
    #[component(name = "dm-closed")]
    DmClosed(String),
    #[component(name = "other")]
    Other(t::RawEvent),
}

/// An edit as older bots get it: without `before`.
pub(crate) fn message_event(u: t::MessageUpdate) -> t::MessageEvent {
    t::MessageEvent {
        message: u.message,
        is_dm: u.is_dm,
    }
}

/// A case 0.5.0 added, as `other` with the wire type and a JSON body. The runtime never
/// builds these for an older bot (it hands it the event as `other` from the start); this
/// keeps the conversion total.
pub(crate) fn raw(e: &t::Event) -> t::RawEvent {
    let (kind, body) = match e {
        t::Event::MemberBanned(b) => (
            "member.banned",
            json!({"member_id": b.member_id, "reason": b.reason}),
        ),
        t::Event::MemberUnbanned(b) => (
            "member.unbanned",
            json!({"member_id": b.member_id, "reason": b.reason}),
        ),
        t::Event::VoiceStateUpdated(s) => match &s.channel_id {
            Some(ch) => ("voice.updated", json!({"channel_id": ch})),
            None => ("voice.left", json!({"member_id": s.member_id})),
        },
        t::Event::InviteCreated(i) => ("invite.created", json!({"invite_id": i.invite_id})),
        t::Event::InviteUsed(u) => (
            "invite.used",
            json!({"invite_id": u.invite_id, "member_id": u.member_id}),
        ),
        _ => ("unknown", json!({})),
    };
    t::RawEvent {
        kind: kind.to_owned(),
        json: body.to_string(),
    }
}

/// `e` before 0.5.0.
pub(crate) fn event(e: t::Event) -> Event {
    use t::Event as E;
    match e {
        E::Ready(x) => Event::Ready(x),
        E::MessageCreated(x) => Event::MessageCreated(x),
        E::MessageUpdated(x) => Event::MessageUpdated(message_event(x)),
        E::MessageDeleted(x) => Event::MessageDeleted(x),
        E::MessagesBulkDeleted(x) => Event::MessagesBulkDeleted(x),
        E::ReactionAdded(x) => Event::ReactionAdded(x),
        E::ReactionRemoved(x) => Event::ReactionRemoved(x),
        E::MemberJoined(m) => Event::MemberJoined(member(m)),
        E::MemberUpdated(m) => Event::MemberUpdated(member(m)),
        E::MemberLeft(x) => Event::MemberLeft(x),
        E::MemberRemoved(x) => Event::MemberRemoved(x),
        E::MemberRolesUpdated(x) => Event::MemberRolesUpdated(x),
        E::MemberTimedOut(x) => Event::MemberTimedOut(x),
        E::ChannelCreated(x) => Event::ChannelCreated(x),
        E::ChannelUpdated(x) => Event::ChannelUpdated(x),
        E::ChannelDeleted(x) => Event::ChannelDeleted(x),
        E::RoleCreated(x) => Event::RoleCreated(x),
        E::RoleUpdated(x) => Event::RoleUpdated(x),
        E::RoleDeleted(x) => Event::RoleDeleted(x),
        E::TypingStarted(x) => Event::TypingStarted(x),
        E::PresenceUpdated(x) => Event::PresenceUpdated(x),
        E::CommunityUpdated(x) => Event::CommunityUpdated(x),
        E::CommandUpdated(x) => Event::CommandUpdated(x),
        E::DmCreated(x) => Event::DmCreated(x),
        E::DmClosed(x) => Event::DmClosed(x),
        E::Other(x) => Event::Other(x),
        added @ (E::MemberBanned(_)
        | E::MemberUnbanned(_)
        | E::VoiceStateUpdated(_)
        | E::InviteCreated(_)
        | E::InviteUsed(_)) => Event::Other(raw(&added)),
    }
}
