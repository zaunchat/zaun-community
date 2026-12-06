//! The coalesced `events` batch envelope (host → client, specification §10.5):
//! `{"v":1,"type":"events","community_id":…,"body":{"events":[event envelope…]}}`.

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use super::{EventEnvelope, RESPONSE_TYPE, raw};
use crate::ids::CommunityId;
use crate::limits::PROTOCOL_VERSION;

/// The `type` of a batch envelope: a frame type, not an event type (§9.2).
pub const EVENTS_TYPE: &str = "events";

/// A batch that breaks the rules of §10.5. Indices count from 0 in `body.events`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BatchError {
    /// Not JSON, not an object, `type` is not `events`, or `body.events` is missing.
    #[error("not an events batch envelope")]
    Malformed,
    /// An element is not a valid §7.4 event envelope.
    #[error("batch element {0} is not a valid event envelope")]
    Element(usize),
    /// An element is itself a batch or a response; batches do not nest.
    #[error("batch element {0} is a nested batch or a response")]
    Nested(usize),
    /// An element's `community_id` or `v` differs from the batch's.
    #[error("batch element {0} has another community_id or v")]
    Mismatch(usize),
}

/// A validated `events` batch. Its events are processed in order, exactly as individual
/// events (§10.5); the batch itself has no stream, sequence or timestamp.
#[derive(Debug, Clone)]
pub struct EventsBatch {
    /// Envelope version.
    pub v: u16,
    /// The community; every element carries the same one.
    pub community_id: CommunityId,
    /// The events, in order.
    pub events: Vec<EventEnvelope>,
}

#[derive(Deserialize)]
struct WireIn {
    v: u16,
    #[serde(rename = "type")]
    kind: String,
    community_id: CommunityId,
    #[serde(deserialize_with = "raw::object_only")]
    body: BodyIn,
}

#[derive(Deserialize)]
struct BodyIn {
    events: Vec<Box<RawValue>>,
}

#[derive(Deserialize)]
struct Peek {
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Serialize)]
struct WireOut<'a> {
    v: u16,
    #[serde(rename = "type")]
    kind: &'static str,
    community_id: CommunityId,
    body: BodyOut<'a>,
}

#[derive(Serialize)]
struct BodyOut<'a> {
    events: &'a [EventEnvelope],
}

impl EventsBatch {
    /// A batch of `events` for `community_id` at [`PROTOCOL_VERSION`].
    #[must_use]
    pub const fn new(community_id: CommunityId, events: Vec<EventEnvelope>) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            community_id,
            events,
        }
    }

    /// Parses a whole (reassembled) batch envelope. All or nothing: the first bad element
    /// fails the batch.
    ///
    /// SPEC: §10.5 says each element's `v` and `community_id` MUST equal the batch's; a batch
    /// carrying `stream`, `sequence` or `timestamp` is not rejected (unknown fields are ignored).
    ///
    /// # Errors
    /// [`BatchError`] for the first rule broken.
    pub fn parse(json: &str) -> Result<Self, BatchError> {
        let mut de = serde_json::Deserializer::from_str(json);
        let wire: WireIn = raw::object_only(&mut de).map_err(|_| BatchError::Malformed)?;
        de.end().map_err(|_| BatchError::Malformed)?;
        if wire.kind != EVENTS_TYPE {
            return Err(BatchError::Malformed);
        }
        let events = wire
            .body
            .events
            .iter()
            .enumerate()
            .map(|(i, raw)| element(i, raw.get()))
            .collect::<Result<Vec<_>, _>>()?;
        let batch = Self {
            v: wire.v,
            community_id: wire.community_id,
            events,
        };
        batch.check().map(|()| batch)
    }

    /// The batch envelope as JSON text, after checking the same rules as [`Self::parse`].
    ///
    /// # Errors
    /// [`BatchError`] for the first rule an element breaks.
    pub fn serialize(&self) -> Result<String, BatchError> {
        self.check()?;
        serde_json::to_string(&WireOut {
            v: self.v,
            kind: EVENTS_TYPE,
            community_id: self.community_id,
            body: BodyOut {
                events: &self.events,
            },
        })
        .map_err(|_| BatchError::Malformed)
    }

    fn check(&self) -> Result<(), BatchError> {
        for (i, e) in self.events.iter().enumerate() {
            if is_wrapper(&e.kind) {
                return Err(BatchError::Nested(i));
            }
            e.validate().map_err(|_| BatchError::Element(i))?;
            if e.community_id != self.community_id || e.v != self.v {
                return Err(BatchError::Mismatch(i));
            }
        }
        Ok(())
    }
}

fn is_wrapper(kind: &str) -> bool {
    kind == EVENTS_TYPE || kind == RESPONSE_TYPE
}

fn element(i: usize, json: &str) -> Result<EventEnvelope, BatchError> {
    let nested = serde_json::from_str::<Peek>(json).is_ok_and(|p| is_wrapper(&p.kind));
    if nested {
        return Err(BatchError::Nested(i));
    }
    serde_json::from_str(json).map_err(|_| BatchError::Element(i))
}
