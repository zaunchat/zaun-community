//! The 0.1.0 records that differ from 0.3.0, with conversions from 0.3.0: a member without
//! its voice channel, a channel without `retention` (`crate::v2::shapes`), and what holds
//! them. Everything inside them that did not change is the 0.3.0 Rust type (wasmtime checks
//! shapes, not types).

use wasmtime::component::{ComponentType, Lower};

use crate::bindings::zaun::bot::types::{
    self as t, Attachment, CommandKind, Message, ModalValue, ReceivedOption, Role,
};
use crate::bindings::zaun::bot::voice::{self as v, PlayerStatus};
use crate::v2::shapes::{Channel, channel, channels};

/// `member` without `voice-channel`.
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
}

pub(crate) fn member(m: t::Member) -> Member {
    Member {
        member_id: m.member_id,
        display_name: m.display_name,
        role_ids: m.role_ids,
        joined_at: m.joined_at,
        bot_id: m.bot_id,
    }
}

#[derive(ComponentType, Lower, Debug, Clone)]
#[component(record)]
pub(crate) struct Resolved {
    members: Vec<Member>,
    roles: Vec<Role>,
    channels: Vec<Channel>,
    messages: Vec<Message>,
    attachments: Vec<Attachment>,
}

fn resolved(r: t::Resolved) -> Resolved {
    Resolved {
        members: r.members.into_iter().map(member).collect(),
        roles: r.roles,
        channels: channels(r.channels),
        messages: r.messages,
        attachments: r.attachments,
    }
}

#[derive(ComponentType, Lower, Debug, Clone)]
#[component(record)]
pub(crate) struct CommandData {
    #[component(name = "command-id")]
    command_id: String,
    name: String,
    kind: CommandKind,
    group: Option<String>,
    #[component(name = "sub-command")]
    sub_command: Option<String>,
    options: Vec<ReceivedOption>,
    resolved: Resolved,
    #[component(name = "target-id")]
    target_id: Option<String>,
}

fn command(c: t::CommandData) -> CommandData {
    CommandData {
        command_id: c.command_id,
        name: c.name,
        kind: c.kind,
        group: c.group,
        sub_command: c.sub_command,
        options: c.options,
        resolved: resolved(c.resolved),
        target_id: c.target_id,
    }
}

#[derive(ComponentType, Lower, Debug, Clone)]
#[component(record)]
pub(crate) struct ComponentData {
    #[component(name = "custom-id")]
    custom_id: String,
    #[component(name = "component-type")]
    component_type: u8,
    values: Vec<String>,
    resolved: Resolved,
}

#[derive(ComponentType, Lower, Debug, Clone)]
#[component(record)]
pub(crate) struct ModalData {
    #[component(name = "custom-id")]
    custom_id: String,
    components: Vec<ModalValue>,
    resolved: Resolved,
}

#[derive(ComponentType, Lower, Debug, Clone)]
#[component(variant)]
pub(crate) enum InteractionData {
    #[component(name = "command")]
    Command(CommandData),
    #[component(name = "component")]
    Component(ComponentData),
    #[component(name = "autocomplete")]
    Autocomplete(CommandData),
    #[component(name = "modal-submit")]
    ModalSubmit(ModalData),
}

#[derive(ComponentType, Lower, Debug, Clone)]
#[component(record)]
pub(crate) struct Interaction {
    #[component(name = "interaction-id")]
    interaction_id: String,
    #[component(name = "bot-id")]
    bot_id: String,
    #[component(name = "channel-id")]
    channel_id: String,
    member: Member,
    #[component(name = "app-permissions")]
    app_permissions: u64,
    locale: Option<String>,
    message: Option<Message>,
    data: InteractionData,
    #[component(name = "created-at")]
    created_at: u64,
}

pub(crate) fn interaction(i: t::Interaction) -> Interaction {
    let data = match i.data {
        t::InteractionData::Command(c) => InteractionData::Command(command(c)),
        t::InteractionData::Autocomplete(c) => InteractionData::Autocomplete(command(c)),
        t::InteractionData::Component(c) => InteractionData::Component(ComponentData {
            custom_id: c.custom_id,
            component_type: c.component_type,
            values: c.values,
            resolved: resolved(c.resolved),
        }),
        t::InteractionData::ModalSubmit(m) => InteractionData::ModalSubmit(ModalData {
            custom_id: m.custom_id,
            components: m.components,
            resolved: resolved(m.resolved),
        }),
    };
    Interaction {
        interaction_id: i.interaction_id,
        bot_id: i.bot_id,
        channel_id: i.channel_id,
        member: member(i.member),
        app_permissions: i.app_permissions,
        locale: i.locale,
        message: i.message,
        data,
        created_at: i.created_at,
    }
}

/// `event`, whose member cases carry the 0.1.0 member.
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

pub(crate) fn event(e: t::Event) -> Event {
    use t::Event as E;
    match e {
        E::Ready(x) => Event::Ready(x),
        E::MessageCreated(x) => Event::MessageCreated(x),
        E::MessageUpdated(x) => Event::MessageUpdated(crate::v4::shapes::message_event(x)),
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
        E::ChannelCreated(x) => Event::ChannelCreated(channel(x)),
        E::ChannelUpdated(x) => Event::ChannelUpdated(channel(x)),
        E::ChannelDeleted(x) => Event::ChannelDeleted(x),
        E::RoleCreated(x) => Event::RoleCreated(x),
        E::RoleUpdated(x) => Event::RoleUpdated(x),
        E::RoleDeleted(x) => Event::RoleDeleted(x),
        E::TypingStarted(x) => Event::TypingStarted(x),
        E::PresenceUpdated(x) => Event::PresenceUpdated(x),
        E::CommunityUpdated(x) => Event::CommunityUpdated(x),
        E::CommandUpdated(x) => Event::CommandUpdated(x),
        E::DmCreated(x) => Event::DmCreated(channel(x)),
        E::DmClosed(x) => Event::DmClosed(x),
        E::Other(x) => Event::Other(x),
        added @ (E::MemberBanned(_)
        | E::MemberUnbanned(_)
        | E::VoiceStateUpdated(_)
        | E::InviteCreated(_)
        | E::InviteUsed(_)) => Event::Other(crate::v4::shapes::raw(&added)),
    }
}

/// `voice-state` without the loop mode, position, length and participants.
#[derive(ComponentType, Lower, Debug, Clone)]
#[component(record)]
pub(crate) struct VoiceState {
    channel: Option<String>,
    status: PlayerStatus,
    current: Option<String>,
    queued: Vec<Option<String>>,
}

pub(crate) fn voice_state(s: v::VoiceState) -> VoiceState {
    VoiceState {
        channel: s.channel,
        status: s.status,
        current: s.current,
        queued: s.queued,
    }
}

/// `voice-event` without `queue-ended`, `audio-low` and `audio-closed`.
#[derive(ComponentType, Lower, Debug, Clone)]
#[component(variant)]
pub(crate) enum VoiceEvent {
    #[component(name = "track-start")]
    TrackStart(Option<String>),
    #[component(name = "track-end")]
    TrackEnd(Option<String>),
    #[component(name = "track-error")]
    TrackError(String),
    #[component(name = "member-joined")]
    MemberJoined(String),
    #[component(name = "member-left")]
    MemberLeft(String),
    #[component(name = "ended")]
    Ended(Option<String>),
}

/// The 0.1.0 event, or `None` for one 0.1.0 bots do not know.
pub(crate) fn voice_event(e: v::VoiceEvent) -> Option<VoiceEvent> {
    use v::VoiceEvent as E;
    Some(match e {
        E::TrackStart(t) => VoiceEvent::TrackStart(t),
        E::TrackEnd(t) => VoiceEvent::TrackEnd(t),
        E::TrackError(t) => VoiceEvent::TrackError(t),
        E::MemberJoined(m) => VoiceEvent::MemberJoined(m),
        E::MemberLeft(m) => VoiceEvent::MemberLeft(m),
        E::Ended(r) => VoiceEvent::Ended(r),
        E::QueueEnded | E::AudioLow(_) | E::AudioClosed => return None,
    })
}
