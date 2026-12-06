//! The end of every pass (`handle`, `tick`): each connection changed since the last pass is
//! flushed within its window, its timers are scheduled again, and its member's presence
//! liveness is brought up to date (§10.5). Nothing else is visited, so an ack costs the
//! same with ten connections or ten thousand.

use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::Engine;
use crate::pipeline::presence_live;
use crate::transport::Effects;

impl Engine {
    /// Flushes, schedules and reconciles the connections touched since the last pass.
    pub(crate) fn settle(&mut self, now: u64, out: &mut Effects) {
        let (touched, mut members) = self.conns.take_touched();
        let budget = self.host.text_budget;
        for tref in &touched {
            let Some(conn) = self.conns.get_mut_unmarked(tref) else {
                continue;
            };
            self.work.visits += 1;
            if !conn.flow.queue.is_empty() {
                self.work.flushes += 1;
                self.work.batches += crate::distrib::flush(conn, budget, now, out);
            }
            let at = conn.next_timer(now);
            members.extend(conn.binding);
            self.conns.schedule(tref, at);
        }
        self.reconcile_presence(members, now);
    }

    /// Records whether each of `members` has a live connection left (a member with several
    /// is live while any of them is); one with none left is forgotten.
    fn reconcile_presence(&mut self, mut members: Vec<(CommunityId, MemberId)>, now: u64) {
        if members.is_empty() || self.host.presences.borrow().is_empty() {
            return;
        }
        members.sort_unstable();
        members.dedup();
        let mut presences = self.host.presences.borrow_mut();
        for (c, m) in members {
            let mut conns = self.conns.all_of_member(c, m).peekable();
            if conns.peek().is_none() {
                presences.remove(c, m, now);
            } else {
                let live = conns.any(|s| presence_live(s, now));
                presences.set_live(c, m, live, now);
            }
        }
    }
}
