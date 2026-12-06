//! `channel_counters` and `member_counters`: the next sequence number and the oldest retained
//! one per stream (ADR-0007). Sequences start at 1 and are gapless.

use rusqlite::{Connection, params};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};

use crate::repo::sql;

/// A stream's counters: the last assigned sequence (`head`, 0 when empty) and the lowest
/// sequence still retained (`low`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counter {
    /// The last assigned sequence; 0 when nothing was assigned.
    pub head: u64,
    /// The oldest retained sequence (events below it were pruned).
    pub low: u64,
}

/// Creates the counters of a new channel.
///
/// # Errors
/// SQLite errors.
pub fn create_channel(conn: &Connection, c: CommunityId, ch: ChannelId) -> rusqlite::Result<()> {
    conn.prepare_cached("INSERT INTO channel_counters (community_id, channel_id) VALUES (?1, ?2)")?
        .execute(params![c.as_bytes(), ch.as_bytes()])?;
    Ok(())
}

/// Creates the counters of a member, if missing (readmission keeps them).
///
/// # Errors
/// SQLite errors.
pub fn create_member(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO member_counters (community_id, member_id) VALUES (?1, ?2) \
         ON CONFLICT DO NOTHING",
    )?
    .execute(params![c.as_bytes(), m.as_bytes()])?;
    Ok(())
}

/// Assigns the next `channel_seq`.
///
/// # Errors
/// SQLite errors; `QueryReturnedNoRows` when the channel has no counters.
pub fn next_channel(conn: &Connection, c: CommunityId, ch: ChannelId) -> rusqlite::Result<u64> {
    conn.prepare_cached(
        "UPDATE channel_counters SET next_seq = next_seq + 1 \
         WHERE community_id = ?1 AND channel_id = ?2 RETURNING next_seq - 1",
    )?
    .query_row(params![c.as_bytes(), ch.as_bytes()], |row| {
        sql::uint(row, 0)
    })
}

/// Assigns the next `member_seq`.
///
/// # Errors
/// SQLite errors; `QueryReturnedNoRows` when the member has no counters.
pub fn next_member(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<u64> {
    conn.prepare_cached(
        "UPDATE member_counters SET next_seq = next_seq + 1 \
         WHERE community_id = ?1 AND member_id = ?2 RETURNING next_seq - 1",
    )?
    .query_row(params![c.as_bytes(), m.as_bytes()], |row| sql::uint(row, 0))
}

/// The counters of a channel; a missing row reads as an empty stream.
///
/// # Errors
/// SQLite errors.
pub fn channel(conn: &Connection, c: CommunityId, ch: ChannelId) -> rusqlite::Result<Counter> {
    read(
        conn,
        "SELECT next_seq - 1, low_seq FROM channel_counters \
         WHERE community_id = ?1 AND channel_id = ?2",
        c,
        ch.as_bytes(),
    )
}

/// The counters of a member's stream; a missing row reads as an empty stream.
///
/// # Errors
/// SQLite errors.
pub fn member(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<Counter> {
    read(
        conn,
        "SELECT next_seq - 1, low_seq FROM member_counters \
         WHERE community_id = ?1 AND member_id = ?2",
        c,
        m.as_bytes(),
    )
}

fn read(conn: &Connection, q: &str, c: CommunityId, key: &[u8; 16]) -> rusqlite::Result<Counter> {
    use rusqlite::OptionalExtension;
    let found = conn
        .prepare_cached(q)?
        .query_row(params![c.as_bytes(), key], |row| {
            Ok(Counter {
                head: sql::uint(row, 0)?,
                low: sql::uint(row, 1)?,
            })
        })
        .optional()?;
    Ok(found.unwrap_or(Counter { head: 0, low: 1 }))
}
