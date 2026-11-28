//! Inbound transport text → envelopes (§5, §7.2, §7.4, §10.5 batches).

use serde::Deserialize;
use serde_json::value::RawValue;

use super::{EVENTS_BATCH_TYPE, ProtocolError};
use crate::envelope::{EventEnvelope, RESPONSE_TYPE, ResponseEnvelope};
use crate::framing::{Inbound, Pushed, Reassembler, classify};
use crate::ids::CommunityId;
use crate::limits::MAX_FRAME;

/// A parsed host → client envelope.
#[derive(Debug)]
pub(super) enum Envelope {
    /// A response.
    Response(ResponseEnvelope),
    /// One event, or a batch's events in order (one frame either way).
    Events(Vec<EventEnvelope>),
}

/// Classifies and reassembles one transport text. `Ok(None)` while fragments are pending.
pub(super) fn reassemble(
    reassembler: &mut Reassembler,
    text: &str,
    now_ms: u64,
) -> Result<Option<String>, ProtocolError> {
    match classify(text) {
        Inbound::NotProtocol => Err(ProtocolError::NotProtocol),
        Inbound::UnknownPrefix => Err(ProtocolError::UnknownPrefix),
        Inbound::MalformedFragment => Err(ProtocolError::MalformedFragment),
        Inbound::Whole(json) if json.len() > MAX_FRAME => Err(ProtocolError::TooLarge),
        Inbound::Whole(json) => Ok(Some(json.to_owned())),
        Inbound::Fragment(fragment) => match reassembler.push(fragment, now_ms) {
            Pushed::Complete(json) => Ok(Some(json)),
            Pushed::Pending | Pushed::Duplicate => Ok(None),
            Pushed::Discarded(reason) => Err(ProtocolError::FragmentDiscarded(reason)),
        },
    }
}

#[derive(Deserialize)]
struct Peek {
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct Batch {
    v: u16,
    community_id: CommunityId,
    body: BatchBody,
}

#[derive(Deserialize)]
struct BatchBody {
    events: Vec<Box<RawValue>>,
}

/// Parses one envelope by its `type`: `response`, `events` (a batch), or an event.
///
/// A batch's elements must be complete events with the batch's `v` and `community_id` and
/// no nested batch (§10.5); the element errors are returned alongside the valid events.
pub(super) fn parse(json: &str) -> Result<(Envelope, Vec<ProtocolError>), ProtocolError> {
    let peek: Peek = serde_json::from_str(json).map_err(|_| ProtocolError::MalformedEnvelope)?;
    match peek.kind.as_str() {
        RESPONSE_TYPE => serde_json::from_str(json)
            .map(|r| (Envelope::Response(r), Vec::new()))
            .map_err(|_| ProtocolError::MalformedEnvelope),
        EVENTS_BATCH_TYPE => {
            let batch: Batch =
                serde_json::from_str(json).map_err(|_| ProtocolError::MalformedEnvelope)?;
            let (events, errors) = batch_events(&batch);
            Ok((Envelope::Events(events), errors))
        }
        _ => event(json).map(|e| (Envelope::Events(vec![e]), Vec::new())),
    }
}

fn event(json: &str) -> Result<EventEnvelope, ProtocolError> {
    serde_json::from_str(json).map_err(|_| ProtocolError::MalformedEnvelope)
}

fn batch_events(batch: &Batch) -> (Vec<EventEnvelope>, Vec<ProtocolError>) {
    let mut events = Vec::with_capacity(batch.body.events.len());
    let mut errors = Vec::new();
    for raw in &batch.body.events {
        let nested = serde_json::from_str::<Peek>(raw.get())
            .is_ok_and(|p| p.kind == EVENTS_BATCH_TYPE || p.kind == RESPONSE_TYPE);
        match event(raw.get()) {
            _ if nested => errors.push(ProtocolError::BadBatch),
            Ok(e) if e.community_id != batch.community_id || e.v != batch.v => {
                errors.push(ProtocolError::BadBatch);
            }
            Ok(e) => events.push(e),
            Err(e) => errors.push(e),
        }
    }
    (events, errors)
}

/// Parses the raw event envelopes of a `sync.events` / `sync.resume` page.
pub(super) fn page_events(raws: &[Box<RawValue>]) -> (Vec<EventEnvelope>, Vec<ProtocolError>) {
    let mut events = Vec::with_capacity(raws.len());
    let mut errors = Vec::new();
    for raw in raws {
        match event(raw.get()) {
            Ok(e) => events.push(e),
            Err(e) => errors.push(e),
        }
    }
    (events, errors)
}
