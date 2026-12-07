//! The timers of the connections that are due (`conn/timers.rs`): an unbound or closing
//! connection past its deadline goes, a member with frames in flight and no ack for
//! `STALL_MS` stalls and is sent `sync.resume_hint` (§10.5), expired fragment reassemblies are dropped (§5.2), and the
//! acknowledged member cursors that are due are written in one transaction. The pass that
//! follows schedules each of them again.

use crate::Engine;
use crate::repo::connections;
use crate::transport::{Control, Effects};

impl Engine {
    /// Runs the timers of every connection due at `now`.
    pub(crate) fn connection_timers(&mut self, now: u64, out: &mut Effects) {
        let mut acks = Vec::new();
        let mut stalled = Vec::new();
        for tref in self.conns.take_due(now) {
            let Some(conn) = self.conns.get_mut(&tref) else {
                continue;
            };
            self.work.timers += 1;
            let pq_gone = !conn.closing
                && conn
                    .pq_off_since
                    .is_some_and(|since| now >= since.saturating_add(crate::conn::PQ_WAIT_MS));
            if pq_gone {
                // Post-quantum did not come back: closed as one without it ever is (ADR-0017).
                conn.closing = true;
                let id = conn.conn_id;
                self.note(format!("connection {id}: no post-quantum; closing it"));
                out.control.push(Control::Close(tref));
                continue;
            }
            if conn.deadline.is_some_and(|d| d <= now) {
                let id = conn.conn_id;
                if let Some(mut state) = self.conns.remove(&tref) {
                    self.persist_ack_of(&mut state, now);
                }
                if let Err(e) = connections::delete(self.db.conn(), id) {
                    self.note(format!("expire connection: {e}"));
                }
                out.control.push(Control::Close(tref));
                continue;
            }
            if conn.flow.stall_due(now) {
                conn.flow.stall();
                stalled.push(tref.clone());
            }
            if let (Some((c, m)), Some(seq)) = (conn.binding, conn.flow.ack_to_persist(now, false))
            {
                acks.push((c, m, seq));
            }
            self.conns.expire_fragments_of(&tref, now);
        }
        self.write_acks(&acks);
        // A stalled member is told at once, not when it next speaks: an idle one would hear
        // nothing until its keep-alive, minutes later (§10.5).
        for tref in stalled {
            self.hint_resume(&tref, "", now, out);
        }
    }
}
