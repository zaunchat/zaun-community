//! History pages and reaction counts (specification §8.5).

use rusqlite::{Connection, params};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId, MessageId};

use crate::repo::messages::{COLUMNS, MessageRecord, decode};
use crate::repo::sql;

/// A page of live messages of `ch` with `low < created_seq < high`, at most `limit`;
/// ascending from `low` when `ascending`, else descending from `high`.
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn page(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
    (low, high): (u64, u64),
    ascending: bool,
    limit: u32,
) -> rusqlite::Result<Vec<MessageRecord>> {
    let order = if ascending { "ASC" } else { "DESC" };
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM messages WHERE community_id = ?1 AND channel_id = ?2 \
         AND created_seq > ?3 AND created_seq < ?4 AND deleted_at IS NULL \
         ORDER BY created_seq {order} LIMIT ?5"
    ))?;
    let high = i64::try_from(high).unwrap_or(i64::MAX);
    stmt.query_map(
        params![c.as_bytes(), ch.as_bytes(), sql::int(low)?, high, limit],
        decode,
    )?
    .collect()
}

/// Reaction counts of a message: `(emoji, count, whether member `me` reacted)`.
///
/// # Errors
/// SQLite errors.
pub fn reactions(
    conn: &Connection,
    c: CommunityId,
    m: MessageId,
    me: MemberId,
) -> rusqlite::Result<Vec<(String, u32, bool)>> {
    let mut stmt = conn.prepare_cached(
        "SELECT emoji, count(*), max(member_id = ?3) FROM reactions \
         WHERE community_id = ?1 AND message_id = ?2 GROUP BY emoji ORDER BY min(created_at)",
    )?;
    stmt.query_map(params![c.as_bytes(), m.as_bytes(), me.as_bytes()], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?))
    })?
    .collect()
}
