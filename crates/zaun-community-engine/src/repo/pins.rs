//! The `message_pins` table (specification §8.5 `message.pin`, `channel.pins`; migration
//! 0027). A pin goes with its message: the schema removes it when the message is deleted or
//! becomes a tombstone.

use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId, MessageId};

use crate::repo::sql;

/// A pin, without its community.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinRecord {
    /// The pinned message.
    pub message_id: MessageId,
    /// Its channel.
    pub channel_id: ChannelId,
    /// When it was pinned, ms; distinct within the channel.
    pub pinned_at: u64,
    /// Who pinned it.
    pub pinned_by: MemberId,
}

const COLUMNS: &str = "message_id, channel_id, pinned_at, pinned_by";

fn decode(row: &Row<'_>) -> rusqlite::Result<PinRecord> {
    Ok(PinRecord {
        message_id: sql::id(row, 0)?,
        channel_id: sql::id(row, 1)?,
        pinned_at: sql::uint(row, 2)?,
        pinned_by: sql::id(row, 3)?,
    })
}

/// The pin of message `m`, if it is pinned.
///
/// # Errors
/// SQLite errors.
pub fn get(conn: &Connection, c: CommunityId, m: MessageId) -> rusqlite::Result<Option<PinRecord>> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM message_pins WHERE community_id = ?1 AND message_id = ?2"
    ))?
    .query_row(params![c.as_bytes(), m.as_bytes()], decode)
    .optional()
}

/// Whether message `m` is pinned.
///
/// # Errors
/// SQLite errors.
pub fn is_pinned(conn: &Connection, c: CommunityId, m: MessageId) -> rusqlite::Result<bool> {
    Ok(get(conn, c, m)?.is_some())
}

/// How many pins channel `ch` has, and the newest one's time.
///
/// # Errors
/// SQLite errors.
pub fn tally(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
) -> rusqlite::Result<(usize, Option<u64>)> {
    conn.prepare_cached(
        "SELECT count(*), max(pinned_at) FROM message_pins \
         WHERE community_id = ?1 AND channel_id = ?2",
    )?
    .query_row(params![c.as_bytes(), ch.as_bytes()], |row| {
        let n: i64 = row.get(0)?;
        Ok((
            usize::try_from(n).unwrap_or(usize::MAX),
            sql::opt_uint(row, 1)?,
        ))
    })
}

/// Pins `pin.message_id`.
///
/// # Errors
/// SQLite errors (a constraint error when it is pinned already).
pub fn insert(conn: &Connection, c: CommunityId, pin: &PinRecord) -> rusqlite::Result<()> {
    conn.prepare_cached(&format!(
        "INSERT INTO message_pins (community_id, {COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5)"
    ))?
    .execute(params![
        c.as_bytes(),
        pin.message_id.as_bytes(),
        pin.channel_id.as_bytes(),
        sql::int(pin.pinned_at)?,
        pin.pinned_by.as_bytes(),
    ])?;
    Ok(())
}

/// Unpins message `m`; whether it was pinned.
///
/// # Errors
/// SQLite errors.
pub fn delete(conn: &Connection, c: CommunityId, m: MessageId) -> rusqlite::Result<bool> {
    let n = conn
        .prepare_cached("DELETE FROM message_pins WHERE community_id = ?1 AND message_id = ?2")?
        .execute(params![c.as_bytes(), m.as_bytes()])?;
    Ok(n > 0)
}

/// Channel `ch`'s pins made before `before` (all when `None`), newest first, at most `limit`.
///
/// # Errors
/// SQLite errors.
pub fn page(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
    before: Option<u64>,
    limit: u32,
) -> rusqlite::Result<Vec<PinRecord>> {
    let before = before.map_or(Ok(i64::MAX), sql::int)?;
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM message_pins WHERE community_id = ?1 AND channel_id = ?2 \
         AND pinned_at < ?3 ORDER BY pinned_at DESC LIMIT ?4"
    ))?
    .query_map(params![c.as_bytes(), ch.as_bytes(), before, limit], decode)?
    .collect()
}
