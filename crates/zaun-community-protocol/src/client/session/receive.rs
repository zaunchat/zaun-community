//! Receiving: transport text → envelopes → cursor-ordered events (§5, §9.4, §10).

use super::{Session, SessionState};
use crate::client::cursors::{Held, Key, Offer};
use crate::client::inbound::{self, Envelope};
use crate::client::{ClientEvent, Gap, ProtocolError, ReceivedEvent};
use crate::command::object::Stream;
use crate::envelope::{EventEnvelope, Stream as WireStream};
use crate::event::{Event, Parsed};

impl Session {
    /// Processes one received transport text at `now_ms`: reassembles fragments, parses the
    /// envelope, correlates responses, orders events by their stream cursors, and queues any
    /// `sync.resume` (after a gap) or `sync.ack` (§10.5) that became due.
    ///
    /// Events are only applied on a verified session; before the welcome (or after a failed
    /// one) they are dropped and the resume after the welcome recovers them.
    ///
    /// SPEC: §10.5 acks what the client has "durably applied". An ack queued here covers the
    /// events returned by this call, so the caller must apply (persist) them before sending
    /// the texts it drains next.
    pub fn receive(&mut self, text: &str, now_ms: u64) -> Vec<ClientEvent> {
        let mut out = Vec::new();
        self.heard_ms = Some(self.heard_ms.map_or(now_ms, |h| h.max(now_ms)));
        let json = match inbound::reassemble(&mut self.reassembler, text, now_ms) {
            Ok(Some(json)) => json,
            Ok(None) => return out,
            Err(e) => {
                out.push(ClientEvent::ProtocolError(e));
                return out;
            }
        };
        let (envelope, errors) = match inbound::parse(&json) {
            Ok(parsed) => parsed,
            Err(e) => {
                out.push(ClientEvent::ProtocolError(e));
                return out;
            }
        };
        out.extend(errors.into_iter().map(ClientEvent::ProtocolError));
        match envelope {
            Envelope::Response(response) => self.on_response(response, now_ms, &mut out),
            Envelope::Events(events) => {
                self.ack.frame(now_ms);
                for event in events {
                    self.on_event(event, &mut out);
                }
            }
        }
        self.after_input(now_ms, &mut out);
        out
    }

    /// Applies one event envelope: version and community checks, body decoding, then
    /// dedup/gap handling on its stream (§10). Unknown types advance the cursor only (§9.4).
    pub(super) fn on_event(&mut self, envelope: EventEnvelope, out: &mut Vec<ClientEvent>) {
        if self.state != SessionState::Ready {
            out.push(ClientEvent::ProtocolError(ProtocolError::NotReady));
            return;
        }
        if self.negotiated_version().is_some_and(|v| v != envelope.v) {
            out.push(ClientEvent::ProtocolError(ProtocolError::WrongVersion(
                envelope.v,
            )));
            return;
        }
        if self
            .community_id()
            .is_some_and(|c| c != envelope.community_id)
        {
            out.push(ClientEvent::ProtocolError(ProtocolError::WrongCommunity));
            return;
        }
        // SPEC: §9.4 says only unknown types are ignored. A known type with a malformed body
        // cannot be applied; it is reported and its cursor still advances, so a bad event
        // cannot wedge the stream in an endless resync.
        let event = match Event::parse(&envelope.kind, envelope.body.get()) {
            Ok(Parsed::Known(event)) => Some(event),
            Ok(Parsed::Unknown) => None,
            Err(_) => {
                let kind = envelope.kind.clone();
                out.push(ClientEvent::ProtocolError(ProtocolError::MalformedEvent(
                    kind,
                )));
                None
            }
        };
        let (key, seq) = match (envelope.stream, envelope.sequence, envelope.channel_id) {
            (WireStream::Member, Some(seq), _) => (Key::Member, seq),
            (WireStream::Channel, Some(seq), Some(id)) => (Key::Channel(id), seq),
            // Live events (validated: no sequence) are delivered as they come.
            _ => return deliver(Held { envelope, event }, out),
        };
        match self.cursors.offer(key, seq, Held { envelope, event }) {
            Offer::Duplicate => {}
            Offer::Ready(ready) => ready.into_iter().for_each(|h| deliver(h, out)),
            Offer::Gap { expected } => {
                let (stream, channel_id) = match key {
                    Key::Member => (Stream::Member, None),
                    Key::Channel(id) => (Stream::Channel, Some(id)),
                };
                out.push(ClientEvent::Gap(Gap {
                    stream,
                    channel_id,
                    expected,
                    received: seq,
                }));
                self.gap_pending = true;
            }
        }
    }

    /// Queues a `sync.resume` for a pending gap and a `sync.ack` when one is due. Both need
    /// a verified, bound session.
    pub(super) fn after_input(&mut self, now_ms: u64, out: &mut Vec<ClientEvent>) {
        if self.state != SessionState::Ready || self.binding.is_none() {
            return;
        }
        for body in std::mem::take(&mut self.follow_ups) {
            match self.submit_resume(&body, now_ms) {
                Ok(_) => self.resumes_in_flight += 1,
                Err(e) => out.push(ClientEvent::ProtocolError(ProtocolError::AutoSend(e))),
            }
        }
        if self.gap_pending && self.resumes_in_flight == 0 {
            self.gap_pending = false;
            if let Err(e) = self.resume_request(now_ms) {
                out.push(ClientEvent::ProtocolError(ProtocolError::AutoSend(e)));
            }
        }
        if self.ack_due(now_ms) {
            // A retry goes when its time comes; the cadence waits a moment for a command.
            let ripe = *self.ack_ripe_ms.get_or_insert(now_ms);
            let go =
                self.ack_retry_ms.is_some() || now_ms >= ripe.saturating_add(super::ACK_LINGER_MS);
            if go && let Err(e) = self.send_acks() {
                out.push(ClientEvent::ProtocolError(ProtocolError::AutoSend(e)));
            }
        }
    }
}

/// Reports an applied event; unknown or malformed ones only moved the cursor.
pub(super) fn deliver(held: Held, out: &mut Vec<ClientEvent>) {
    if let Some(event) = held.event {
        out.push(ClientEvent::Event(Box::new(ReceivedEvent {
            envelope: held.envelope,
            event,
        })));
    }
}
