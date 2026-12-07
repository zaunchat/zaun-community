//! Catching up behind every hello of a bound session (§6.3): `sync.resume` from the cursors,
//! the viewed channel first, pipelined so it costs no extra round trip.

use super::Session;
use crate::client::cursors::Viewing;
use crate::client::pending::Origin;
use crate::client::{ClientError, ClientEvent, ProtocolError};
use crate::command::object::Stream;

/// Catch-up requests (`sync.resume`, `sync.events`) in flight at once at most: the host
/// answers a connection's requests in order, so the viewed channel's page, asked first, is
/// not queued behind every other channel's.
const CATCH_UP_IN_FLIGHT: usize = 2;

impl Session {
    /// A new hello on a bound session: what earlier sync requests would still bring is read
    /// again from the cursors, so they are dropped; then `sync.resume` goes right behind the
    /// hello. The host forgets nothing it stored, but it pushed nothing while this session
    /// was away, and frames that reached the client before the welcome were dropped.
    pub(super) fn resume_behind_hello(&mut self, now_ms: u64) -> Result<(), ClientError> {
        if self.binding.is_none() {
            return Ok(());
        }
        self.pending.remove_where(|o| matches!(o, Origin::Resume));
        self.follow_ups.clear();
        self.resumes_in_flight = 0;
        self.gap_pending = false;
        self.resume_owed = false;
        let community = self.community_id();
        for body in self.cursors.catch_up_bodies() {
            let id = self.submit(&body, community, None, Origin::Resume, now_ms)?;
            if let Some(p) = self.pending.get_mut(&id) {
                p.early = true;
            }
            self.resumes_in_flight += 1;
            self.stats.resumes += 1;
        }
        Ok(())
    }

    /// Sends queued `sync.events` follow-ups (streams a page left with `has_more`): the
    /// member stream and the viewed channel first, at most [`CATCH_UP_IN_FLIGHT`] at once. A
    /// channel in the background is not read now (§10.5): its head is noted as past the
    /// cursor, and it is read when viewed.
    pub(super) fn send_follow_ups(&mut self, now_ms: u64, out: &mut Vec<ClientEvent>) {
        let viewed = match self.cursors.viewing() {
            Viewing::Channel(id) => Some(id),
            Viewing::Unknown | Viewing::None => None,
        };
        let mut queue = std::mem::take(&mut self.follow_ups);
        queue.retain(|f| match (f.stream, f.channel_id) {
            (Stream::Channel, Some(id)) if self.cursors.in_background(id) => {
                self.cursors.note_head(id, f.after.saturating_add(1));
                false
            }
            _ => true,
        });
        // Stable: the member stream (no channel) and the viewed channel first, then as asked.
        queue.sort_by_key(|f| f.channel_id.is_some() && f.channel_id != viewed);
        let mut queue = queue.into_iter();
        while self.resumes_in_flight < CATCH_UP_IN_FLIGHT {
            let Some(body) = queue.next() else { break };
            match self.submit_resume(&body, now_ms) {
                Ok(_) => self.resumes_in_flight += 1,
                Err(e) => out.push(ClientEvent::ProtocolError(ProtocolError::AutoSend(e))),
            }
        }
        self.follow_ups.extend(queue);
    }
}
