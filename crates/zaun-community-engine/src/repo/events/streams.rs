//! Reading one stream's stored events in sequence order (§10.2).

use rusqlite::{Connection, params};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};

use crate::repo::sql;

/// One stored event in a stream read: its sequence and its payload text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamEvent {
    /// `channel_seq` or `member_seq`.
    pub seq: u64,
    /// The envelope JSON without `sequence`.
    pub payload: String,
}

/// Channel-stream events of `ch` with `channel_seq > after`, at most `limit`.
///
/// # Errors
/// SQLite errors.
pub fn channel_range(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
    after: u64,
    limit: u32,
) -> rusqlite::Result<Vec<StreamEvent>> {
    let mut stmt = conn.prepare(
        "SELECT channel_seq, payload FROM events WHERE community_id = ?1 AND channel_id = ?2 \
         AND channel_seq > ?3 ORDER BY channel_seq LIMIT ?4",
    )?;
    stmt.query_map(
        params![c.as_bytes(), ch.as_bytes(), sql::int(after)?, limit],
        decode,
    )?
    .collect()
}

/// Member-stream events of `m` with `member_seq > after`, at most `limit`.
///
/// # Errors
/// SQLite errors.
pub fn member_range(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    after: u64,
    limit: u32,
) -> rusqlite::Result<Vec<StreamEvent>> {
    let mut stmt = conn.prepare(
        "SELECT ms.member_seq, e.payload FROM member_stream ms \
         JOIN events e ON e.event_id = ms.event_id \
         WHERE ms.community_id = ?1 AND ms.member_id = ?2 AND ms.member_seq > ?3 \
         ORDER BY ms.member_seq LIMIT ?4",
    )?;
    stmt.query_map(
        params![c.as_bytes(), m.as_bytes(), sql::int(after)?, limit],
        decode,
    )?
    .collect()
}

fn decode(row: &rusqlite::Row<'_>) -> rusqlite::Result<StreamEvent> {
    Ok(StreamEvent {
        seq: sql::uint(row, 0)?,
        payload: text(row.get(1)?),
    })
}

/// Payloads are written from `&str`, so they are UTF-8; a corrupt row decodes lossily and
/// fails later as JSON.
pub(crate) fn text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_default()
}
