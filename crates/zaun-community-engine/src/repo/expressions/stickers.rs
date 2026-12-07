//! `message_stickers`: the stickers a message shows, in order (§8.16). Rows outlive their
//! sticker (clients show a placeholder) and go with the message's content (trigger).

use rusqlite::{Connection, params};
use zaun_community_protocol::ids::{CommunityId, ExpressionId, MessageId};

use crate::repo::sql::id;

/// Records the stickers of a new message.
///
/// # Errors
/// SQLite errors.
pub fn set(
    conn: &Connection,
    c: CommunityId,
    m: MessageId,
    ids: &[ExpressionId],
) -> rusqlite::Result<()> {
    let mut stmt = conn.prepare_cached(
        "INSERT INTO message_stickers (community_id, message_id, position, expression_id) \
         VALUES (?1, ?2, ?3, ?4)",
    )?;
    for (position, x) in ids.iter().enumerate() {
        let position = i64::try_from(position).unwrap_or(i64::MAX);
        stmt.execute(params![c.as_bytes(), m.as_bytes(), position, x.as_bytes()])?;
    }
    Ok(())
}

/// A message's stickers, in order.
///
/// # Errors
/// SQLite errors.
pub fn of(conn: &Connection, c: CommunityId, m: MessageId) -> rusqlite::Result<Vec<ExpressionId>> {
    conn.prepare_cached(
        "SELECT expression_id FROM message_stickers WHERE community_id = ?1 AND message_id = ?2 \
         ORDER BY position",
    )?
    .query_map(params![c.as_bytes(), m.as_bytes()], |r| id(r, 0))?
    .collect()
}
