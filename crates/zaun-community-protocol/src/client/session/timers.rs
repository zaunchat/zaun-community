//! Time-driven work: retries and give-ups (§7.3), fragment expiry (§5.2), acks (§10.5).

use super::{KEEP_ALIVE_MS, RESUME_AFTER_SILENCE_MS, Session, SessionState};
use crate::client::outbound::{envelope_text, frame};
use crate::client::pending::Origin;
use crate::client::{ClientError, ClientEvent, ProtocolError};
use crate::command::Body;
use crate::command::sync::Ack;
use crate::envelope::ErrorBody;
use crate::error_code::ErrorCode;
use crate::ids::RequestId;

/// How many recent ack ids to remember.
const ACK_IDS: usize = 16;

impl Session {
    /// Drives timers at `now_ms`: discards stale fragment reassemblies, resends due requests
    /// with the same text (commands only once the welcome is verified), abandons requests
    /// after the give-up time, and queues a `sync.ack` when 15 s passed since the first
    /// unacked frame or when a refused ack's retry time has come.
    pub fn poll_timeouts(&mut self, now_ms: u64) -> Vec<ClientEvent> {
        let mut out = Vec::new();
        self.reassembler.expire(now_ms);
        let ready = self.state == SessionState::Ready;
        let due = self
            .pending
            .due(now_ms, &self.config.retry, ready, self.heard_ms);
        for (request_id, pending) in due.expired {
            if pending.origin == Origin::Resume {
                self.resumes_in_flight = self.resumes_in_flight.saturating_sub(1);
            }
            out.push(ClientEvent::GaveUp {
                request_id,
                kind: pending.kind,
            });
        }
        // Offline, a resend would only queue behind the first copy; back online, a few at a
        // time (`budget.rs`).
        let resend = if self.transport_up {
            due.resend
        } else {
            Vec::new()
        };
        for id in resend {
            if !self.budget.take(now_ms) {
                break;
            }
            if let Err(e) = self.resend(&id, now_ms) {
                out.push(ClientEvent::ProtocolError(ProtocolError::AutoSend(e)));
            }
        }
        self.rehello_due(now_ms, &mut out);
        if let Err(e) = self.keep_alive(now_ms) {
            out.push(ClientEvent::ProtocolError(ProtocolError::AutoSend(e)));
        }
        self.after_input(now_ms, &mut out);
        out
    }

    /// Whether the session sent nothing for longer than [`RESUME_AFTER_SILENCE_MS`]: the
    /// host stopped pushing to it meanwhile (§10.5).
    pub(super) fn silent_too_long(&self, now_ms: u64) -> bool {
        self.keeps_alive()
            && self
                .sent_ms
                .is_some_and(|t| now_ms.saturating_sub(t) > RESUME_AFTER_SILENCE_MS)
    }

    fn keeps_alive(&self) -> bool {
        self.config.keep_alive && self.state == SessionState::Ready && self.binding.is_some()
    }

    /// The keep-alive (§10.5): after [`KEEP_ALIVE_MS`] without sending anything, a `sync.ack`
    /// with the cursors keeps the member active at the host; after longer than
    /// [`RESUME_AFTER_SILENCE_MS`] (the session could not send, e.g. the app was suspended),
    /// a `sync.resume` catches up what the host left out.
    fn keep_alive(&mut self, now_ms: u64) -> Result<(), ClientError> {
        if !self.keeps_alive() {
            return Ok(());
        }
        let Some(sent) = self.sent_ms else {
            return Ok(());
        };
        if self.silent_too_long(now_ms) {
            self.resume_request(now_ms)?;
        } else if now_ms.saturating_sub(sent) >= KEEP_ALIVE_MS && self.ack_retry_ms.is_none() {
            self.send_acks()?;
            self.sent_ms = Some(now_ms);
        }
        Ok(())
    }

    /// Re-frames a pending request's stored text (fresh fragment id) and reschedules it.
    pub(super) fn resend(&mut self, id: &RequestId, now_ms: u64) -> Result<(), ClientError> {
        let budget = self.config.text_budget;
        let retry = self.config.retry;
        let Some(p) = self.pending.get_mut(id) else {
            return Ok(());
        };
        let messages = frame(&p.text, budget)?;
        p.attempt = p.attempt.saturating_add(1);
        p.next_ms = retry.next_at(now_ms, p.attempt, None);
        p.refused = false;
        self.transmit.extend(messages);
        self.stats.resends += 1;
        self.sent_ms = Some(now_ms);
        Ok(())
    }

    /// Sends `sync.ack` with the current cursors (§10.5). Acks are not tracked for retries
    /// with the same text: a refused one is replaced by a new one (`ack_refused`).
    pub(super) fn send_acks(&mut self) -> Result<(), ClientError> {
        let community = self.community_id();
        for body in self.cursors.ack_bodies() {
            let id = RequestId::random()?;
            let text = envelope_text(&body, Some(id), community, None)?;
            self.transmit.extend(frame(&text, self.config.text_budget)?);
            if self.ack_ids.len() == ACK_IDS {
                self.ack_ids.pop_front();
            }
            let channels = body.channels.iter().map(|c| c.channel_id).collect();
            self.ack_ids.push_back((id, channels));
            self.stats.acks += 1;
        }
        self.ack.reset();
        self.ack_ripe_ms = None;
        self.ack_retry_ms = None;
        Ok(())
    }

    /// Whether a `sync.ack` is due at `now_ms`: a refused ack's retry time has come, or, with
    /// no retry pending, the 16-frame / 15 s cadence or 8 signal-only frames (§10.5). A pending retry holds back the
    /// cadence, so nothing is acked before the host's `retry_after_ms`.
    pub(super) fn ack_due(&self, now_ms: u64) -> bool {
        self.ack_retry_ms
            .map_or_else(|| self.ack.due(now_ms), |at| now_ms >= at)
    }

    /// The host refused the ack at `ack_ids[index]` (§10.5). A transient refusal
    /// (`RATE_LIMITED`, `BUSY`, `INTERNAL`) marks its channels for the next ack and schedules
    /// one new ack, built from the cursors as they are then, `retry_after_ms` later (the
    /// retry policy's first refused delay without a hint); it is reported as
    /// [`ClientEvent::Retrying`]. `HELLO_REQUIRED` (the host restarted) says hello again.
    /// Other refusals are dropped.
    pub(super) fn ack_refused(
        &mut self,
        index: usize,
        error: ErrorBody,
        now_ms: u64,
        out: &mut Vec<ClientEvent>,
    ) {
        if error.code == ErrorCode::HelloRequired {
            return self.lost_by_host(now_ms, out);
        }
        if !crate::client::retry::is_transient(&error) {
            return;
        }
        let Some((request_id, channels)) = self.ack_ids.get_mut(index) else {
            return;
        };
        let request_id = *request_id;
        let channels = std::mem::take(channels);
        self.cursors.mark_unacked(&channels);
        let wait = error
            .extras
            .retry_after_ms
            .unwrap_or_else(|| self.config.retry.refused_delay(1));
        let at = now_ms.saturating_add(wait);
        let at = self.ack_retry_ms.map_or(at, |pending| pending.max(at));
        self.ack_retry_ms = Some(at);
        out.push(ClientEvent::Retrying {
            request_id,
            kind: Ack::NAME,
            error,
            retry_at_ms: at,
        });
    }
}
