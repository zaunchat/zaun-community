//! Membership timers run by the tick (specification §6.4, §8.9; governance.md §3): the end
//! of probation (period elapsed **and** activity requirement met → `active`), the expiry of
//! pending requests (the member is deleted, its binding ends) and the end of a suspension
//! with an `until`. Each item runs in its own short transaction; at most [`BATCH`] per kind
//! and pass.

#[path = "mbr_defaults.rs"]
pub(crate) mod mbr_defaults;
#[path = "mbr_timer_notify.rs"]
mod mbr_timer_notify;
#[path = "mbr_timer_ops.rs"]
mod mbr_timer_ops;

use rusqlite::{Connection, params};
use zaun_community_protocol::event::{Event, MemberRemoved, RemovalReason};
use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::Engine;
use crate::service::{REMOVED_KEEP_MS, ServiceError, event_envelope};
use crate::transport::Effects;

/// Items per kind and pass.
const BATCH: u32 = 100;

/// Due `(community, member)` pairs of one query.
fn due(conn: &Connection, sql: &str, now: u64) -> rusqlite::Result<Vec<(CommunityId, MemberId)>> {
    let now = i64::try_from(now).unwrap_or(i64::MAX);
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map(params![now, BATCH], |row| {
        Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, Vec<u8>>(1)?))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (c, m) = row?;
        if let (Ok(c), Ok(m)) = (<[u8; 32]>::try_from(c), <[u8; 16]>::try_from(m)) {
            out.push((CommunityId::from_bytes(c), MemberId::from_bytes(m)));
        }
    }
    Ok(out)
}

// Each query's `WHERE` implies a partial index's (`members_probation_due`,
// `members_suspension_due`), so a pass reads only the due rows, not every member in the state.
const PROBATION: &str = "SELECT community_id, member_id FROM members \
     WHERE state = 'probation' AND probation_until <= ?1 LIMIT ?2";
const SUSPENDED: &str = "SELECT community_id, member_id FROM members \
     WHERE state = 'suspended' AND suspended_until IS NOT NULL AND suspended_until <= ?1 \
     LIMIT ?2";
const EXPIRED: &str =
    "SELECT community_id, member_id FROM membership_requests WHERE expires_at <= ?1 LIMIT ?2";

impl Engine {
    /// Runs every due membership timer.
    pub(crate) fn membership_timers(&mut self, now: u64, out: &mut Effects) {
        let lists = [PROBATION, SUSPENDED, EXPIRED].map(|q| due(self.db.conn(), q, now));
        let [probation, suspended, expired] = lists.map(|l| {
            l.unwrap_or_else(|e| {
                self.note(format!("membership timer: {e}"));
                Vec::new()
            })
        });
        for (c, m) in probation {
            let r = self
                .db
                .transaction(|tx| mbr_timer_ops::end_probation(tx, c, m, now));
            self.noted(r);
        }
        for (c, m) in suspended {
            let r = self
                .db
                .transaction(|tx| mbr_timer_ops::end_suspension(tx, c, m, now));
            self.noted(r);
        }
        for (c, m) in expired {
            match self
                .db
                .transaction(|tx| mbr_timer_ops::expire(tx, c, m, now))
            {
                Ok(true) => self.end_expired(c, m, now, out),
                other => self.noted(other.map(|_| ())),
            }
        }
    }

    fn noted(&mut self, r: Result<(), ServiceError>) {
        if let Err(e) = r {
            self.note(format!("membership timer: {e:?}"));
        }
    }

    /// The expired member's live connection gets `member.removed{expired}`, then closes
    /// after the grace period (§6.1). Its row is already gone, so a racing command finds no
    /// binding.
    fn end_expired(&mut self, c: CommunityId, m: MemberId, now: u64, out: &mut Effects) {
        self.guard.signals.forget(c, m);
        let Some(tref) = self.conns.of_member(c, m).map(|s| s.tref.clone()) else {
            return;
        };
        let event = Event::MemberRemoved(MemberRemoved {
            reason: RemovalReason::Expired,
        });
        if let Ok(json) = event_envelope(&event, c, None, "live", now, None) {
            self.send_json(&tref, &json, out);
        }
        if let Some(conn) = self.conns.get_mut(&tref) {
            conn.closing = true;
            conn.removed = Some(RemovalReason::Expired);
            conn.deadline = Some(now.saturating_add(REMOVED_KEEP_MS));
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::{EXPIRED, PROBATION, SUSPENDED};
    use crate::db::Writer;

    fn plan(w: &Writer, sql: &str) -> String {
        let mut stmt = w
            .conn()
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap();
        let rows = stmt
            .query_map(rusqlite::params![0_i64, 100_i64], |r| r.get::<_, String>(3))
            .unwrap();
        rows.map(Result::unwrap).collect::<Vec<_>>().join("\n")
    }

    /// The per-second pass must not read every member: each query searches an index.
    #[test]
    fn timer_queries_search_an_index() {
        let dir = tempfile::tempdir().unwrap();
        let w = Writer::open(&dir.path().join("host.db")).unwrap();
        for (sql, index) in [
            (PROBATION, "members_probation_due ("),
            (SUSPENDED, "members_suspension_due ("),
        ] {
            let plan = plan(&w, sql);
            assert!(
                plan.contains(&format!("SEARCH members USING INDEX {index}")),
                "{sql}: {plan}"
            );
            assert!(!plan.contains("SCAN members"), "{sql}: {plan}");
        }
        let plan = plan(&w, EXPIRED);
        assert!(
            plan.contains("USING INDEX membership_requests_expiry"),
            "{plan}"
        );
    }
}
