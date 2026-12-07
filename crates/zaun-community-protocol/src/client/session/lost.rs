//! The host lost this session (§6.2, §6.3): it restarted, so it answers `HELLO_REQUIRED`, to
//! an ack the session sent itself or unasked, as a restarted host tells every bound
//! connection. Either way the session says hello again, which also catches up.

use super::{Session, SessionState};
use crate::client::retry::jitter;
use crate::client::{ClientEvent, ProtocolError};

/// A restarted host tells all its connections at once; each waits a random part of this
/// before its hello, so the host is not asked to sign every welcome in the same moment.
pub const REHELLO_SPREAD_MS: u64 = 5_000;

impl Session {
    /// The host refused one of this session's own acks with `HELLO_REQUIRED`: hello now.
    pub(super) fn lost_by_host(&mut self, now_ms: u64, out: &mut Vec<ClientEvent>) {
        if self.state == SessionState::Ready
            && let Err(e) = self.hello(now_ms)
        {
            out.push(ClientEvent::ProtocolError(ProtocolError::AutoSend(e)));
        }
    }

    /// A `HELLO_REQUIRED` without a `request_id`: the host restarted. A session waiting for
    /// a welcome already said hello; a ready one says it within [`REHELLO_SPREAD_MS`].
    pub(super) fn host_restarted(&mut self, now_ms: u64) {
        if self.state == SessionState::Ready && self.rehello_at.is_none() {
            self.rehello_at = Some(now_ms.saturating_add(jitter(REHELLO_SPREAD_MS)));
        }
    }

    /// Says the hello [`Session::host_restarted`] scheduled, once its time has come.
    pub(super) fn rehello_due(&mut self, now_ms: u64, out: &mut Vec<ClientEvent>) {
        if self.rehello_at.is_some_and(|at| now_ms >= at) {
            self.rehello_at = None;
            self.lost_by_host(now_ms, out);
        }
    }
}
