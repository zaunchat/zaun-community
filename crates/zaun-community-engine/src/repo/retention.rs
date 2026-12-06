//! Retention and eviction run by `tick` (`schema.md`, "Retention and eviction").
//!
//! Each [`STEPS`] entry deletes at most about [`BATCH`] rows per statement and runs in a
//! transaction of its own, so a large backlog never becomes one long transaction: the ticker
//! runs a step again while its batch came back full, a bounded number of times per pass.
//! Lockdowns and resolved reports are swept by `service::moderation_tick`.

use rusqlite::{Connection, params};
use zaun_community_protocol::limits::SLOWMODE_MAX_S;

use crate::repo::sql;

mod events;
mod messages;

/// Rows per statement and, roughly, per step.
pub const BATCH: usize = 1_000;
/// One hour in milliseconds.
const HOUR_MS: u64 = 3_600_000;
/// One day in milliseconds.
pub(crate) const DAY_MS: u64 = 24 * HOUR_MS;
/// Seven days in milliseconds.
const WEEK_MS: u64 = 7 * DAY_MS;
/// Channel-stream events are kept 30 days (`limits.channel_stream_retention`), or less when
/// the channel's `retention_s` is shorter.
pub const CHANNEL_STREAM_MS: u64 = 30 * DAY_MS;
/// Audit entries are kept 180 days (`limits.audit_retention`).
pub const AUDIT_MS: u64 = 180 * DAY_MS;

/// One retention step: removes up to about [`BATCH`] rows due at `now`; returns how many.
pub type Step = fn(&Connection, u64) -> rusqlite::Result<usize>;

/// Every step with its name, in order. Messages go before the channel events, so a message
/// removed by retention has its events redacted before they age out.
pub const STEPS: &[(&str, Step)] = &[
    ("outbox", outbox),
    ("invites", invites),
    ("idempotency", idempotency),
    ("audit log", audit_log),
    ("slowmode", slowmode),
    ("bans", bans),
    ("message age", messages::by_age),
    ("message count", messages::by_count),
    ("channel events", events::channel),
    ("member journal age", events::member_age),
    ("member journal size", events::member_size),
];

/// Runs every step once in `conn`; returns the rows removed.
///
/// # Errors
/// SQLite errors.
pub fn sweep(conn: &Connection, now: u64) -> rusqlite::Result<usize> {
    let mut n = 0;
    for (_, step) in STEPS {
        n += step(conn, now)?;
    }
    Ok(n)
}

fn limit() -> i64 {
    BATCH as i64
}

/// `done` outbox rows older than an hour.
fn outbox(conn: &Connection, now: u64) -> rusqlite::Result<usize> {
    conn.prepare_cached(
        "DELETE FROM outbox WHERE event_id IN (SELECT event_id FROM outbox \
         WHERE state = 'done' AND done_at < ?1 LIMIT ?2)",
    )?
    .execute(params![sql::int(now.saturating_sub(HOUR_MS))?, limit()])
}

/// Invitations expired, revoked or used up for more than seven days.
fn invites(conn: &Connection, now: u64) -> rusqlite::Result<usize> {
    conn.prepare_cached(
        "DELETE FROM invites WHERE rowid IN (SELECT rowid FROM invites \
         WHERE (expires_at IS NOT NULL AND expires_at < ?1) \
         OR (revoked_at IS NOT NULL AND revoked_at < ?1) \
         OR (max_uses IS NOT NULL AND uses >= max_uses AND created_at < ?1) LIMIT ?2)",
    )?
    .execute(params![sql::int(now.saturating_sub(WEEK_MS))?, limit()])
}

/// Expired idempotency records.
fn idempotency(conn: &Connection, now: u64) -> rusqlite::Result<usize> {
    crate::repo::idempotency::purge(conn, now)
}

/// Audit entries older than [`AUDIT_MS`].
fn audit_log(conn: &Connection, now: u64) -> rusqlite::Result<usize> {
    conn.prepare_cached(
        "DELETE FROM audit_log WHERE seq IN (SELECT seq FROM audit_log \
         WHERE created_at < ?1 ORDER BY created_at LIMIT ?2)",
    )?
    .execute(params![sql::int(now.saturating_sub(AUDIT_MS))?, limit()])
}

/// Slowmode rows older than the longest slowmode: they can no longer block anything.
fn slowmode(conn: &Connection, now: u64) -> rusqlite::Result<usize> {
    let longest = u64::from(SLOWMODE_MAX_S) * 1_000;
    conn.prepare_cached(
        "DELETE FROM slowmode_state WHERE rowid IN (SELECT rowid FROM slowmode_state \
         WHERE last_ms < ?1 LIMIT ?2)",
    )?
    .execute(params![sql::int(now.saturating_sub(longest))?, limit()])
}

/// Bans whose `expires_at` passed; permanent bans stay.
fn bans(conn: &Connection, now: u64) -> rusqlite::Result<usize> {
    conn.prepare_cached(
        "DELETE FROM bans WHERE rowid IN (SELECT rowid FROM bans \
         WHERE expires_at IS NOT NULL AND expires_at < ?1 LIMIT ?2)",
    )?
    .execute(params![sql::int(now)?, limit()])
}
