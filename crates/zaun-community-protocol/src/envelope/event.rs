//! Event envelope (host → client, §7.4).

use serde::{Deserialize, Deserializer, Serialize, de::Error as _};
use serde_json::value::RawValue;

use super::{RESPONSE_TYPE, Stream, raw};
use crate::ids::{ChannelId, CommunityId, MemberId};

/// Largest integer a JSON number may carry here (`2^53 − 1`, §2).
pub const MAX_JSON_INTEGER: u64 = (1 << 53) - 1;

/// An event envelope that breaks the rules of §7.4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EventError {
    /// A channel- or member-stream event without `sequence`.
    #[error("sequence is required on channel and member streams")]
    SequenceMissing,
    /// A live event with a `sequence`.
    #[error("sequence must be absent on the live stream")]
    SequenceOnLive,
    /// A channel-stream event without `channel_id`.
    #[error("channel_id is required on the channel stream")]
    ChannelIdMissing,
    /// `timestamp` or `sequence` at or above `2^53`.
    #[error("integer exceeds 2^53 - 1")]
    IntegerTooLarge,
    /// `type` is `response`, or `body` is not an object.
    #[error("not an event envelope")]
    NotAnEvent,
}

/// `{ "v", "type", "community_id", "channel_id"?, "stream", "sequence"?, "timestamp",
/// "actor_id", "body" }` (§7.4). Deserialisation validates with [`EventEnvelope::validate`].
#[derive(Debug, Clone, Serialize)]
pub struct EventEnvelope {
    /// Envelope version.
    pub v: u16,
    /// Event name (§9.2).
    #[serde(rename = "type")]
    pub kind: String,
    /// The community.
    pub community_id: CommunityId,
    /// Present for channel-stream and channel-related member-stream events.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    /// The stream.
    pub stream: Stream,
    /// `channel_seq` or `member_seq`; absent on the live stream.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sequence: Option<u64>,
    /// Host time of acceptance, ms since the Unix epoch.
    pub timestamp: u64,
    /// The member who caused the event; `null` for host-initiated events.
    pub actor_id: Option<MemberId>,
    /// The event body object.
    pub body: Box<RawValue>,
}

impl EventEnvelope {
    /// Checks the §7.4 rules: `sequence` present on channel/member streams and absent on live,
    /// `channel_id` on the channel stream, integers below `2^53`, an object body.
    ///
    /// # Errors
    /// The first rule broken.
    pub fn validate(&self) -> Result<(), EventError> {
        if self.kind == RESPONSE_TYPE || !self.body.get().starts_with('{') {
            return Err(EventError::NotAnEvent);
        }
        match (self.stream, self.sequence) {
            (Stream::Live, Some(_)) => return Err(EventError::SequenceOnLive),
            (Stream::Channel | Stream::Member, None) => return Err(EventError::SequenceMissing),
            _ => {}
        }
        if self.stream == Stream::Channel && self.channel_id.is_none() {
            return Err(EventError::ChannelIdMissing);
        }
        if self.timestamp > MAX_JSON_INTEGER || self.sequence.unwrap_or(0) > MAX_JSON_INTEGER {
            return Err(EventError::IntegerTooLarge);
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for EventEnvelope {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let wire: Wire = raw::object_only(d)?;
        Self::try_from(wire).map_err(D::Error::custom)
    }
}

// SPEC: §7.4 says `sequence` is "absent for live" and `actor_id` is "null for host-initiated
// events". We read a `null` sequence as absent and an absent `actor_id` as null; we always
// write `actor_id` (as `null` when none) and omit an absent `sequence`/`channel_id`.
#[derive(Deserialize)]
struct Wire {
    v: u16,
    #[serde(rename = "type")]
    kind: String,
    community_id: CommunityId,
    #[serde(default)]
    channel_id: Option<ChannelId>,
    stream: Stream,
    #[serde(default)]
    sequence: Option<u64>,
    timestamp: u64,
    #[serde(default)]
    actor_id: Option<MemberId>,
    body: Box<RawValue>,
}

impl TryFrom<Wire> for EventEnvelope {
    type Error = EventError;

    fn try_from(w: Wire) -> Result<Self, EventError> {
        let event = Self {
            v: w.v,
            kind: w.kind,
            community_id: w.community_id,
            channel_id: w.channel_id,
            stream: w.stream,
            sequence: w.sequence,
            timestamp: w.timestamp,
            actor_id: w.actor_id,
            body: w.body,
        };
        event.validate().map(|()| event)
    }
}
