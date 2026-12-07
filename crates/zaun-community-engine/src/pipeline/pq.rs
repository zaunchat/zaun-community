//! Post-quantum off and on again (ADR-0017): a ratchet re-sync turns the KEM off until each
//! side has received a message from the new ratchet (the agents' content-free `EREADY`
//! exchange). Meanwhile nothing is sent on the connection: pushes wait in its flow queue
//! (bounded: past `QUEUE_MAX` it stalls and the member catches up with `sync.resume`), typing
//! lists in its held map, and direct frames are dropped (the client asks again). When the KEM
//! is back both ways, all of it goes; if it is not back within `PQ_WAIT_MS`, the connection
//! closes (`engine/timers.rs`).

use zaun_community_protocol::envelope::{ErrorBody, ResponseEnvelope};

use crate::Engine;
use crate::transport::{Effects, TransportRef};

impl Engine {
    pub(crate) fn on_post_quantum(
        &mut self,
        tref: &TransportRef,
        on: bool,
        now: u64,
        out: &mut Effects,
    ) {
        let Some(conn) = self.conns.get_mut(tref) else {
            return;
        };
        if !on {
            conn.pq_off_since.get_or_insert(now);
            let at = conn.next_timer(now);
            self.conns.schedule(tref, at);
            return;
        }
        if conn.pq_off_since.take().is_none() {
            return;
        }
        // A restarted host's nudge (§6.3) could not go while post-quantum was off.
        let restarted = conn.version.is_none() && conn.binding.is_some() && !conn.closing;
        self.conns.touch(tref);
        if restarted {
            let nudge = ResponseEnvelope::error(None, ErrorBody::hello_required());
            self.respond(tref, &nudge, out);
        }
        self.release_typing(tref, out);
        // What overflowed the queue meanwhile is read with `sync.resume`: say so now.
        self.hint_resume(tref, "", now, out);
    }
}
