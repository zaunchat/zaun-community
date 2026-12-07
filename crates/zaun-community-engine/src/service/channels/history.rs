//! What a member may read of one channel's history now (specification §8.5, §10.6): the one
//! rule `message.history`, `sync.*`, reactions, report evidence, replies, attachments and
//! interactions share.
//!
//! A message is readable when its sequence is above the member's floor and above what both
//! the policy stamped on it (`history_rev`) and the current policy hide: `last_n(n)` hides up
//! to `head − n`; `since_joined` and `none` hide up to the member's access sequence (the head
//! when it last gained access, or when its last `none` session started); `full` hides nothing.

use rusqlite::Connection;
use zaun_community_protocol::model::HistoryAccess;

use crate::prelude::*;
use crate::repo::messages::MessageRecord;
use crate::repo::{channels, counters, delivery};

/// What a policy hides at head `head` for a member whose access sequence is `access`.
#[must_use]
pub fn policy_low(policy: HistoryAccess, head: u64, access: u64) -> u64 {
    match policy {
        HistoryAccess::LastN(n) => head.saturating_sub(u64::from(n)),
        HistoryAccess::SinceJoined | HistoryAccess::None => access,
        HistoryAccess::Full => 0,
    }
}

/// One member's read window in one channel at one instant.
#[derive(Debug, Clone)]
pub struct Window {
    /// The channel's head.
    pub head: u64,
    /// The §10.6 floor (`floor_seq − 1`); the head when the member has no floor row.
    floor: u64,
    /// The access sequence; the head when the member has no floor row.
    access: u64,
    /// The current policy and its revision.
    current: (HistoryAccess, u64),
}

impl Window {
    /// Reads `actor`'s window in `view`'s channel. A missing floor row reads as the head
    /// (fail closed).
    ///
    /// # Errors
    /// SQLite errors.
    pub fn load(conn: &Connection, actor: &Actor, view: &ChannelView) -> rusqlite::Result<Self> {
        let head = counters::channel(conn, actor.community, view.id())?.head;
        let (floor, access) =
            match delivery::floor_and_access(conn, actor.community, actor.id(), view.id())? {
                Some((floor_seq, access)) => (floor_seq.saturating_sub(1), access),
                None => (head, head),
            };
        Ok(Self {
            head,
            floor,
            access,
            current: (view.rec.history, view.rec.history_rev),
        })
    }

    /// The floor reported to the member (§10.6): its own, raised by what the current policy
    /// hides.
    #[must_use]
    pub fn floor(&self) -> u64 {
        self.floor
            .max(policy_low(self.current.0, self.head, self.access))
    }

    /// What `policy`, stamped on a message, hides from this member now: the sequences at or
    /// below the result (`message.search` bounds each revision with it).
    #[must_use]
    pub fn hidden_by(&self, policy: HistoryAccess) -> u64 {
        policy_low(policy, self.head, self.access)
    }

    /// Whether message `m` of this channel is within the window: above the floor and allowed
    /// by the policy stamped on it. A missing revision fails closed (`last_n(0)`).
    ///
    /// # Errors
    /// SQLite errors.
    pub fn allows(
        &self,
        conn: &Connection,
        actor: &Actor,
        view: &ChannelView,
        m: &MessageRecord,
    ) -> rusqlite::Result<bool> {
        if m.created_seq <= self.floor() {
            return Ok(false);
        }
        Ok(m.created_seq > self.stamp_low(conn, actor, view, m)?)
    }

    /// What the policy stamped on `m` hides. A missing revision fails closed (`last_n(0)`).
    fn stamp_low(
        &self,
        conn: &Connection,
        actor: &Actor,
        view: &ChannelView,
        m: &MessageRecord,
    ) -> rusqlite::Result<u64> {
        let stamped = if m.policy_rev == self.current.1 {
            self.current.0
        } else {
            channels::policy(conn, actor.community, view.id(), m.policy_rev)?
                .unwrap_or(HistoryAccess::LastN(0))
        };
        Ok(policy_low(stamped, self.head, self.access))
    }

    /// When the policy stamped on `m` hides it: the sequences `(first, last)` of the run of
    /// its revision's messages that policy hides too (every one at or below `m`'s bound), so
    /// a page can skip the run in one step. `None` when `m`'s stamp does not hide it.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn hidden_run(
        &self,
        conn: &Connection,
        actor: &Actor,
        view: &ChannelView,
        m: &MessageRecord,
    ) -> rusqlite::Result<Option<(u64, u64)>> {
        let low = self.stamp_low(conn, actor, view, m)?;
        if m.created_seq > low {
            return Ok(None);
        }
        let span = channels::rev_span(conn, actor.community, view.id(), m.policy_rev)?;
        Ok(span.map(|(first, last)| (first, last.min(low))))
    }

    /// The lowest cursor channel-stream reads (`sync.events`, `sync.resume`) start above: the
    /// floor, raised past the last message stamped `since_joined` or `none` at or below the
    /// member's access sequence. Events carry no stamp, so such a message's `message.created`
    /// is withheld by moving the start, not by filtering rows.
    // SPEC: this also withholds the events of `full`-stamped messages older than that last
    // one; `message.history`, which checks each message, still serves them, and the floor
    // reported here tells the client not to treat the range as a gap.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn stream_floor(
        &self,
        conn: &Connection,
        actor: &Actor,
        view: &ChannelView,
    ) -> rusqlite::Result<u64> {
        let floor = self.floor();
        if self.access <= floor {
            return Ok(floor);
        }
        let hidden =
            channels::last_restricted_message(conn, actor.community, view.id(), self.access)?;
        Ok(floor.max(hidden))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_policy_hides_its_own_range() {
        assert_eq!(policy_low(HistoryAccess::Full, 50, 20), 0);
        assert_eq!(policy_low(HistoryAccess::LastN(10), 50, 20), 40);
        assert_eq!(policy_low(HistoryAccess::LastN(100), 50, 20), 0);
        assert_eq!(policy_low(HistoryAccess::SinceJoined, 50, 20), 20);
        assert_eq!(policy_low(HistoryAccess::None, 50, 20), 20);
    }
}
