//! Sending a [`Prepared`] command: one an application stored before sending, so it goes out
//! with the same `request_id` and bytes in this session or after a restart (§7.3).

use super::Session;
use super::outbound::Sent;
use crate::client::pending::Origin;
use crate::client::{ClientError, Prepared};
use crate::ids::RequestId;

impl Session {
    /// Sends `command` and tracks it for retries like [`Session::send`]. `first_ms` is when it
    /// was first made: a command older than the give-up time (24 h, which is also how long a
    /// host keeps its idempotency record) is abandoned at the next timer. Sending one that is
    /// already pending in this session does nothing: the session resends it itself.
    ///
    /// # Errors
    /// As [`Session::send`].
    pub fn send_prepared(
        &mut self,
        command: &Prepared,
        first_ms: u64,
        now_ms: u64,
    ) -> Result<RequestId, ClientError> {
        self.check_ready(command.community)?;
        let id = command.request_id;
        if self.pending.get_mut(&id).is_some() {
            return Ok(id);
        }
        let sent = Sent {
            kind: command.kind,
            community: command.community,
            origin: Origin::User,
            first_ms: first_ms.min(now_ms),
        };
        self.submit_text(id, command.text.clone(), sent, now_ms)?;
        Ok(id)
    }

    /// Whether request `id` still waits for its answer in this session.
    #[must_use]
    pub fn is_pending(&self, id: &RequestId) -> bool {
        self.pending.contains(id)
    }
}
