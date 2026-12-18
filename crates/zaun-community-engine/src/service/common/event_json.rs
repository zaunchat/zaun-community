//! Event envelopes as JSON (specification §7.4). The protocol's `Event` enum is not
//! `Serialize`, so its body is serialised per variant here.

use serde_json::{Map, Value, json};

use crate::prelude::*;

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
        E::PinsUpdated(b) => v(b),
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
        E::MemberBanned(b) | E::MemberUnbanned(b) => v(b),
        E::InviteCreated(b) => v(b),
        E::InviteUsed(b) => v(b),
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
        E::VoiceKeysRequest(b) => v(b),
        E::SignalTyping(b) => v(b),
        E::BotUpdated(b) => v(b),
        E::BotRemoved(b) => v(b),
        E::CommandUpdated(b) => v(b),
        E::CommandPermissionsUpdated(b) => v(b),
        E::InteractionCreated(b) => v(b),
        E::InteractionMessage(b) => v(b),
        E::InteractionModal(b) => v(b),
        E::InteractionAutocomplete(b) => v(b),
        E::InteractionFailed(b) => v(b),
        E::DmCreated(b) => v(b),
        E::DmRequestCreated(b) => v(b),
        E::DmRequestAccepted(b) => v(b),
        E::DmRequestClosed(b) => v(b),
        E::DmClosed(b) => v(b),
        E::SignalPresence(b) => v(b),
        E::SyncResumeHint(b) => v(b),
        E::ChannelActivity(b) => v(b),
        E::ExpressionCreated(b) | E::ExpressionUpdated(b) => v(b),
        E::ExpressionDeleted(b) => v(b),
        E::AutomodRulesUpdated(b) => v(b),
        E::AutomodAlert(b) => v(b),
        E::SafetyAlert(b) => v(b),
        E::E2eeCommitted(b) => v(b),
        E::E2eeWelcome(b) => v(b),
        E::E2eeKeyPackagesLow(b) => v(b),
        E::E2eeRosterDue(b) => v(b),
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
        Event::E2eeWelcome(b) => Some(b.channel_id),
        Event::E2eeRosterDue(b) => Some(b.channel_id),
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
/// An envelope written by [`envelope`] gets `sequence` spliced into its text, byte for byte
/// what decoding, inserting and encoding again gives; any other payload takes that slower
/// path.
///
/// # Errors
/// The payload is not a JSON object.
pub fn render(payload: &str, sequence: Option<u64>) -> serde_json::Result<String> {
    let Some(seq) = sequence else {
        return Ok(payload.to_owned());
    };
    if let Some(spliced) = splice_sequence(payload, seq) {
        return Ok(spliced);
    }
    let mut map: Map<String, Value> = serde_json::from_str(payload)?;
    map.insert("sequence".into(), Value::from(seq));
    serde_json::to_string(&map)
}

/// `payload` with `"sequence":seq` where serialising the envelope with it would put it.
///
/// [`envelope`] writes its keys sorted (`serde_json`'s map keeps them in order): `actor_id`,
/// `body`, `channel_id`?, `community_id`, `stream`, `timestamp`, `type`, `v`. So `sequence`
/// goes right before the top-level `"stream"`, the last `,"stream":"` in the text; what
/// follows it holds only flat scalars (one `}`, no `{` or `[`), which a `"stream"` inside the
/// body never would. `None` for any other shape, or when a `"sequence":` key is there
/// already (a body value that is a string never contains it unescaped).
fn splice_sequence(payload: &str, seq: u64) -> Option<String> {
    if !payload.starts_with("{\"actor_id\":") || payload.contains("\"sequence\":") {
        return None;
    }
    let at = payload.rfind(",\"stream\":\"")?;
    let tail = payload.get(at..)?;
    let flat = tail.ends_with('}') && tail.matches('}').count() == 1 && !tail.contains(['{', '[']);
    if !flat {
        return None;
    }
    let head = payload.get(..at)?;
    Some(format!("{head},\"sequence\":{seq}{tail}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zaun_community_protocol::event::{PresenceSignal, PresenceSignals};

    /// What `render` did before the splice: decode, insert, encode.
    fn decoded(payload: &str, seq: u64) -> String {
        let mut map: Map<String, Value> = serde_json::from_str(payload).unwrap();
        map.insert("sequence".into(), Value::from(seq));
        serde_json::to_string(&map).unwrap()
    }

    fn stored(channel: bool, body: &Value) -> String {
        let mut env = json!({
            "v": 1, "type": "message.created", "community_id": "AAAA", "stream": "channel",
            "timestamp": 1_795_478_400_000u64, "actor_id": "BBBB", "body": body,
        });
        if channel {
            env["channel_id"] = json!("CCCC");
        }
        serde_json::to_string(&env).unwrap()
    }

    #[test]
    fn the_spliced_sequence_is_byte_for_byte_the_decoded_one() {
        let tricky = json!({
            "content": "a \"stream\":\"x\" and \"sequence\": 5, ,\"stream\":\"y\"}",
            "stream": "nested",
            "embeds": [{ "stream": "deeper", "v": 2 }],
            "unicode": "é ✓ \u{1}",
        });
        let payloads = [
            stored(true, &tricky),
            stored(false, &tricky),
            stored(true, &json!({})),
            envelope(
                &Event::SignalPresence(PresenceSignals {
                    presences: vec![PresenceSignal {
                        member_id: MemberId::from_bytes([3; 16]),
                        status: zaun_community_protocol::command::signal::PresenceStatus::Idle,
                        activity: None,
                    }],
                }),
                CommunityId::from_bytes([1; 32]),
                Some(ChannelId::from_bytes([2; 16])),
                "member",
                7,
                Some(MemberId::from_bytes([4; 16])),
            )
            .unwrap(),
        ];
        for p in &payloads {
            for seq in [0, 1, 42, u64::MAX] {
                assert!(splice_sequence(p, seq).is_some(), "{p}");
                assert_eq!(render(p, Some(seq)).unwrap(), decoded(p, seq));
            }
            assert_eq!(render(p, None).unwrap(), *p);
        }
    }

    #[test]
    fn other_shapes_take_the_decoding_path() {
        let with_key = stored(true, &json!({ "sequence": 9 }));
        let reordered = r#"{"v":1,"stream":"channel","body":{},"actor_id":null}"#;
        let body_last = r#"{"actor_id":null,"community_id":"A","stream":"x","zz":{"a":1}}"#;
        let has_sequence = decoded(&stored(true, &json!({})), 3);
        for p in [
            with_key.as_str(),
            reordered,
            body_last,
            has_sequence.as_str(),
        ] {
            assert!(splice_sequence(p, 5).is_none(), "{p}");
            assert_eq!(render(p, Some(5)).unwrap(), decoded(p, 5));
        }
    }
}
