//! Queueing a tracked request: frame it, piggyback a due ack, record it for retries (§7.3,
//! §10.5).

use super::{Session, SessionState};
use crate::client::ClientError;
use crate::client::outbound::{envelope_text, frame};
use crate::client::pending::{Origin, Pending};
use crate::command::Body;
use crate::ids::{ChannelId, CommunityId, RequestId};

impl Session {
    /// Serialises once, frames, queues and records a tracked request.
    pub(super) fn submit<B: Body>(
        &mut self,
        body: &B,
        community: Option<CommunityId>,
        channel: Option<ChannelId>,
        origin: Origin,
        now_ms: u64,
    ) -> Result<RequestId, ClientError> {
        let id = RequestId::random()?;
        let text = envelope_text(body, Some(id), community, channel)?;
        let sent = Sent {
            kind: B::NAME,
            community,
            origin,
            first_ms: now_ms,
        };
        self.submit_text(id, text, sent, now_ms)?;
        Ok(id)
    }

    /// Frames and queues `text` (request `id`) and records it for retries.
    pub(super) fn submit_text(
        &mut self,
        id: RequestId,
        text: zeroize::Zeroizing<String>,
        sent: Sent,
        now_ms: u64,
    ) -> Result<(), ClientError> {
        // Silent past the host's activity window: catch up first, in the same flush, so the
        // host reads the resume before the command (§10.5).
        let origin = sent.origin;
        if !matches!(origin, Origin::Hello(_) | Origin::Resume) && self.silent_too_long(now_ms) {
            self.resume_request(now_ms)?;
        }
        self.transmit.extend(frame(&text, self.config.text_budget)?);
        self.sent_ms = Some(now_ms);
        self.ack.commanded();
        // A due ack goes with the command, in the same flush (§10.5).
        if self.state == SessionState::Ready
            && !matches!(origin, Origin::Hello(_))
            && self.ack_retry_ms.is_none()
            && self.ack.due(now_ms)
        {
            self.send_acks()?;
        }
        let pending = Pending {
            kind: sent.kind,
            community: sent.community,
            text,
            origin,
            first_ms: sent.first_ms,
            attempt: 1,
            next_ms: self.config.retry.next_at(now_ms, 1, None),
            refused: false,
            early: false,
        };
        self.pending.insert(id, pending);
        Ok(())
    }
}

/// What a tracked request is, besides its text.
#[derive(Debug, Clone, Copy)]
pub(super) struct Sent {
    pub(super) kind: &'static str,
    pub(super) community: Option<CommunityId>,
    pub(super) origin: Origin,
    /// When it was first sent: the give-up time counts from here (§7.3).
    pub(super) first_ms: u64,
}
