//! What the transport says about reaching the relays (§7.3): while no relay is reachable a
//! resend would only queue behind the first copy, which SimpleX keeps and delivers once the
//! network is back, so resends wait; once it is back they wait one initial delay more, for
//! that first copy and its answer.

use super::Session;

impl Session {
    /// The transport lost every relay (`false`) or reaches one again (`true`) at `now_ms`.
    pub fn set_transport(&mut self, up: bool, now_ms: u64) {
        if up && !self.transport_up {
            self.pending
                .defer_all(now_ms.saturating_add(self.config.retry.initial_ms));
        }
        self.transport_up = up;
    }
}
