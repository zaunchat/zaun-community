//! Retention and eviction run by `tick` (`schema.md`, "Retention and eviction"), in small
//! statements of their own.

use rusqlite::Connection;

use super::sql;

/// One hour in milliseconds.
const HOUR_MS: u64 = 3_600_000;
/// Seven days in milliseconds.
const WEEK_MS: u64 = 7 * 24 * HOUR_MS;

/// Deletes `done` outbox rows older than an hour, invitations expired, revoked or used up for
/// more than seven days, and expired idempotency records. Returns the rows deleted.
///
/// # Errors
/// SQLite errors.
pub fn sweep(conn: &Connection, now: u64) -> rusqlite::Result<usize> {
    let hour_ago = sql::int(now.saturating_sub(HOUR_MS))?;
    let week_ago = sql::int(now.saturating_sub(WEEK_MS))?;
    let mut n = conn.execute(
        "DELETE FROM outbox WHERE state = 'done' AND done_at < ?1",
        [hour_ago],
    )?;
    n += conn.execute(
        "DELETE FROM invites WHERE (expires_at IS NOT NULL AND expires_at < ?1) \
         OR (revoked_at IS NOT NULL AND revoked_at < ?1) \
         OR (max_uses IS NOT NULL AND uses >= max_uses AND created_at < ?1)",
        [week_ago],
    )?;
    n += super::idempotency::purge(conn, now)?;
    Ok(n)
}
