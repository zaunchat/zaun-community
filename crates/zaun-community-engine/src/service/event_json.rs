//! Event envelopes as JSON (specification §7.4). The protocol's `Event` enum is not
//! `Serialize`, so its body is serialised per variant here.

use serde_json::{Map, Value, json};
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};

/// The JSON body of `event`.
///
/// # Errors
/// Serialisation failures.
pub fn body(event: &Event) -> serde_json::Result<Value> {
    use Event as E;
    use serde_json::to_value as v;
    match event {
        E::MessageCreated(b) => v(b),
        E::MessageUpdated(b) => v(b),
        E::MessageDeleted(b) => v(b),
        E::MessagesBulkDeleted(b) => v(b),
        E::ReactionAdded(b) | E::ReactionRemoved(b) => v(b),
        E::CommunityUpdated(b) => v(b),
        E::DescriptorUpdated(b) => v(b),
        E::ChannelCreated(b) => v(b),
        E::ChannelUpdated(b) => v(b),
        E::ChannelDeleted(b) => v(b),
        E::ChannelReordered(b) => v(b),
        E::RoleCreated(b) | E::RoleUpdated(b) => v(b),
        E::RoleDeleted(b) => v(b),
        E::RoleReordered(b) => v(b),
        E::MemberRolesUpdated(b) => v(b),
        E::MemberTimedOut(b) => v(b),
        E::MemberJoined(b) | E::MemberUpdated(b) | E::MembershipRequested(b) => v(b),
        E::MemberLeft(b) => v(b),
        E::MemberRemoved(b) => v(b),
        E::MembershipUpdated(b) => v(b),
        E::AdmissionPolicyUpdated(b) => v(b),
        E::LockdownUpdated(b) => v(b),
        E::ReportCreated(b) | E::ReportUpdated(b) => v(b),
        E::AttachmentUpdated(b) => v(b),
        E::VoiceJoined(b) => v(b),
        E::VoiceLeft(b) => v(b),
        E::VoiceUpdated(b) => v(b),
        E::VoiceSignal(b) => v(b),
        E::VoiceKeys(b) => v(b),
        E::SignalTyping(b) => v(b),
        E::BotUpdated(b) => v(b),
        E::BotRemoved(b) => v(b),
        E::CommandUpdated(b) => v(b),
        E::InteractionCreated(b) => v(b),
        E::InteractionMessage(b) => v(b),
        E::InteractionModal(b) => v(b),
        E::InteractionAutocomplete(b) => v(b),
        E::InteractionFailed(b) => v(b),
        E::DmCreated(b) => v(b),
        E::DmClosed(b) => v(b),
        E::SignalPresence(b) => v(b),
    }
}

/// The channel a member-stream event concerns, for the envelope's `channel_id` (§7.4).
#[must_use]
pub fn related_channel(event: &Event) -> Option<ChannelId> {
    match event {
        Event::ChannelCreated(b) => Some(b.channel.channel_id),
        Event::ChannelUpdated(b) => Some(b.channel_id),
        Event::ChannelDeleted(b) => Some(b.channel_id),
        Event::VoiceJoined(b) => Some(b.channel_id),
        Event::VoiceLeft(b) => Some(b.channel_id),
        Event::VoiceUpdated(b) => Some(b.channel_id),
        _ => None,
    }
}

/// A complete event envelope without `sequence` (added by [`render`]).
///
/// # Errors
/// Serialisation failures.
pub fn envelope(
    event: &Event,
    community: CommunityId,
    channel: Option<ChannelId>,
    stream: &str,
    timestamp: u64,
    actor: Option<MemberId>,
) -> serde_json::Result<String> {
    let mut env = json!({
        "v": zaun_community_protocol::limits::PROTOCOL_VERSION,
        "type": event.name(),
        "community_id": community,
        "stream": stream,
        "timestamp": timestamp,
        "actor_id": actor,
        "body": body(event)?,
    });
    if let (Some(ch), Some(map)) = (channel, env.as_object_mut()) {
        map.insert("channel_id".into(), serde_json::to_value(ch)?);
    }
    serde_json::to_string(&env)
}

/// A stored envelope with `sequence` set (or unchanged for a live event).
///
/// # Errors
/// The payload is not a JSON object.
pub fn render(payload: &str, sequence: Option<u64>) -> serde_json::Result<String> {
    let Some(seq) = sequence else {
        return Ok(payload.to_owned());
    };
    let mut map: Map<String, Value> = serde_json::from_str(payload)?;
    map.insert("sequence".into(), Value::from(seq));
    serde_json::to_string(&map)
}
