//! Message retention (specification §8.2 `retention`; `schema.md`, "Retention and
//! eviction"): messages older than their channel's `retention_s` (`max_age_s`), and the
//! oldest beyond its `retention_count` (`max_count`), are deleted with their reactions and
//! attachments (the attachments' files go to the trash), and their stored events are
//! redacted like a deletion's.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MessageId};

use super::BATCH;
use crate::repo::{message_events, sql};

/// Channels with a limit of the given column, and the limit.
fn limited(
    conn: &Connection,
    column: &str,
) -> rusqlite::Result<Vec<(CommunityId, ChannelId, u64)>> {
    conn.prepare_cached(&format!(
        "SELECT community_id, channel_id, {column} FROM channels WHERE {column} IS NOT NULL"
    ))?
    .query_map([], |row| {
        Ok((sql::id(row, 0)?, sql::id(row, 1)?, sql::uint(row, 2)?))
    })?
    .collect()
}

/// Messages past their channel's `retention_s`, oldest first.
pub(super) fn by_age(conn: &Connection, now: u64) -> rusqlite::Result<usize> {
    let mut n = 0;
    for (c, ch, keep_s) in limited(conn, "retention_s")? {
        if n >= BATCH {
            break;
        }
        let cut = now.saturating_sub(keep_s.saturating_mul(1_000));
        let ids: Vec<MessageId> = conn
            .prepare_cached(
                "SELECT message_id FROM messages WHERE community_id = ?1 AND channel_id = ?2 \
                 AND created_at < ?3 ORDER BY created_at LIMIT ?4",
            )?
            .query_map(
                params![
                    c.as_bytes(),
                    ch.as_bytes(),
                    sql::int(cut)?,
                    (BATCH - n) as i64
                ],
                |row| sql::id(row, 0),
            )?
            .collect::<rusqlite::Result<_>>()?;
        n += remove(conn, c, &ids)?;
    }
    Ok(n)
}

/// The oldest messages beyond their channel's `retention_count` live messages; tombstones
/// among them go too.
pub(super) fn by_count(conn: &Connection, _now: u64) -> rusqlite::Result<usize> {
    let mut n = 0;
    for (c, ch, keep) in limited(conn, "retention_count")? {
        if n >= BATCH {
            break;
        }
        // The newest live message that falls outside the limit.
        let edge: Option<i64> = conn
            .prepare_cached(
                "SELECT created_seq FROM messages WHERE community_id = ?1 AND channel_id = ?2 \
                 AND deleted_at IS NULL ORDER BY created_seq DESC LIMIT 1 OFFSET ?3",
            )?
            .query_row(
                params![c.as_bytes(), ch.as_bytes(), sql::int(keep)?],
                |row| row.get(0),
            )
            .optional()?;
        let Some(edge) = edge else { continue };
        let ids: Vec<MessageId> = conn
            .prepare_cached(
                "SELECT message_id FROM messages WHERE community_id = ?1 AND channel_id = ?2 \
                 AND created_seq <= ?3 ORDER BY created_seq LIMIT ?4",
            )?
            .query_map(
                params![c.as_bytes(), ch.as_bytes(), edge, (BATCH - n) as i64],
                |row| sql::id(row, 0),
            )?
            .collect::<rusqlite::Result<_>>()?;
        n += remove(conn, c, &ids)?;
    }
    Ok(n)
}

/// Deletes messages `ids` of community `c` and redacts their stored events.
fn remove(conn: &Connection, c: CommunityId, ids: &[MessageId]) -> rusqlite::Result<usize> {
    let mut stmt =
        conn.prepare_cached("DELETE FROM messages WHERE community_id = ?1 AND message_id = ?2")?;
    let mut n = 0;
    for m in ids {
        n += stmt.execute(params![c.as_bytes(), m.as_bytes()])?;
        message_events::redact(conn, c, *m)?;
    }
    Ok(n)
}
