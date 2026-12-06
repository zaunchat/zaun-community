//! Unit tests of [`crate::service::moderation::lock_expire::moderation_tick`] and the lockdown row codec on a bare
//! schema (foreign keys off, so no community fixture is needed).

use rusqlite::{Connection, params};
use zaun_community_protocol::ids::{CommunityId, LockdownId, MemberId};
use zaun_community_protocol::permissions::LockdownRestrictions as L;

use crate::repo::audit::active_lockdown;
use crate::repo::moderation::lockdown_expiry as mod_lockdown_ops;
use crate::repo::moderation::lockdowns::{self as mod_lockdowns, LockdownRow};
use crate::service::moderation::lock_expire::moderation_tick;

const DAY: u64 = 86_400_000;

fn schema() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!("../../migrations/0001_initial.sql"))
        .unwrap();
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    conn
}

fn row(flags: L, expires_at: u64) -> LockdownRow {
    LockdownRow {
        id: LockdownId::random().unwrap(),
        flags,
        newcomer_window_s: 60,
        forced_slowmode_s: 5,
        actor: MemberId::random().unwrap(),
        actor_top: Some(3),
        reason: Some("raid".into()),
        created_at: 0,
        expires_at,
    }
}

fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn every_restriction_round_trips_through_the_resolver_read() {
    let conn = schema();
    let c = CommunityId::from_slice(&[1; 32]).unwrap();
    let stored = row(L::all(), 10 * DAY);
    mod_lockdowns::insert(&conn, c, &stored).unwrap();
    assert_eq!(mod_lockdowns::open(&conn, c).unwrap(), Some(stored));
    let (live, slow) = active_lockdown(&conn, c, 1).unwrap().unwrap();
    assert_eq!(
        (live.restrictions, live.newcomer_window_ms, slow),
        (L::all(), 60_000, 5)
    );
}

#[test]
fn the_tick_ends_expired_lockdowns_and_purges_past_retention() {
    let conn = schema();
    let c = CommunityId::from_slice(&[1; 32]).unwrap();
    let other = CommunityId::from_slice(&[2; 32]).unwrap();
    mod_lockdowns::insert(&conn, c, &row(L::PAUSE_JOINS, 1_000)).unwrap();
    let live = row(L::PAUSE_JOINS, 10 * DAY);
    mod_lockdowns::insert(&conn, other, &live).unwrap();
    assert_eq!(moderation_tick(&conn, 2_000).unwrap(), 1);
    assert!(mod_lockdowns::open(&conn, c).unwrap().is_none());
    assert!(mod_lockdowns::open(&conn, other).unwrap().is_some());
    // The host itself ended it: no member is recorded as the actor.
    let audited = "SELECT count(*) FROM audit_log WHERE action = 'lockdown.expire' \
                   AND actor_member_id IS NULL";
    assert_eq!(count(&conn, audited), 1);
    let reporter = MemberId::random().unwrap();
    for (id, status, closed) in [(1u8, "resolved", Some(0i64)), (2, "open", None)] {
        let outcome = closed.map(|_| "no_action");
        conn.execute(
            "INSERT INTO reports (community_id, report_id, reporter_member_id, target_kind, \
             target_member_id, category, status, outcome, created_at, updated_at, closed_at) \
             VALUES (?1, ?2, ?3, 'member', ?3, 'spam', ?4, ?5, 0, 0, ?6)",
            params![
                c.as_bytes(),
                [id; 16],
                reporter.as_bytes(),
                status,
                outcome,
                closed
            ],
        )
        .unwrap();
    }
    mod_lockdown_ops::end(&conn, other, live.id, 3_000, None).unwrap();
    let removed = moderation_tick(&conn, 181 * DAY).unwrap();
    assert_eq!(removed, 3, "two ended lockdowns and one resolved report");
    assert_eq!(count(&conn, "SELECT count(*) FROM lockdowns"), 0);
    assert_eq!(
        count(&conn, "SELECT count(*) FROM reports WHERE status = 'open'"),
        1
    );
}
