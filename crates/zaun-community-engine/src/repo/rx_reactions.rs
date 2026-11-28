//! Writes and lookups on the `reactions` table (specification §8.5). Counts for the message
//! object are in `repo::message_read`.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::ids::{CommunityId, MemberId, MessageId};

/// What a message already carries, for one `reaction.add`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmojiState {
    /// Distinct emoji on the message.
    pub distinct: usize,
    /// Someone already reacted with this emoji.
    pub present: bool,
    /// The member already reacted with this emoji.
    pub mine: bool,
}

/// The state of `emoji` on message `m` for member `me`.
///
/// # Errors
/// SQLite errors.
pub fn state(
    conn: &Connection,
    c: CommunityId,
    m: MessageId,
    me: MemberId,
    emoji: &str,
) -> rusqlite::Result<EmojiState> {
    conn.query_row(
        "SELECT count(DISTINCT emoji), coalesce(max(emoji = ?3), 0), \
         coalesce(max(emoji = ?3 AND member_id = ?4), 0) \
         FROM reactions WHERE community_id = ?1 AND message_id = ?2",
        params![c.as_bytes(), m.as_bytes(), emoji, me.as_bytes()],
        |row| {
            let distinct: i64 = row.get(0)?;
            Ok(EmojiState {
                distinct: usize::try_from(distinct).unwrap_or(usize::MAX),
                present: row.get(1)?,
                mine: row.get(2)?,
            })
        },
    )
}

/// Whether `member` reacted to `m` with `emoji`.
///
/// # Errors
/// SQLite errors.
pub fn exists(
    conn: &Connection,
    c: CommunityId,
    m: MessageId,
    member: MemberId,
    emoji: &str,
) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT 1 FROM reactions WHERE community_id = ?1 AND message_id = ?2 \
         AND member_id = ?3 AND emoji = ?4",
        params![c.as_bytes(), m.as_bytes(), member.as_bytes(), emoji],
        |_| Ok(()),
    )
    .optional()
    .map(|r| r.is_some())
}

/// Records `member`'s `emoji` on `m`.
///
/// # Errors
/// SQLite errors.
pub fn insert(
    conn: &Connection,
    c: CommunityId,
    m: MessageId,
    member: MemberId,
    emoji: &str,
    now: u64,
) -> rusqlite::Result<()> {
    let now = i64::try_from(now).map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
    conn.execute(
        "INSERT INTO reactions (community_id, message_id, member_id, emoji, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![c.as_bytes(), m.as_bytes(), member.as_bytes(), emoji, now],
    )?;
    Ok(())
}

/// Removes `member`'s `emoji` from `m`.
///
/// # Errors
/// SQLite errors.
pub fn delete(
    conn: &Connection,
    c: CommunityId,
    m: MessageId,
    member: MemberId,
    emoji: &str,
) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM reactions WHERE community_id = ?1 AND message_id = ?2 \
         AND member_id = ?3 AND emoji = ?4",
        params![c.as_bytes(), m.as_bytes(), member.as_bytes(), emoji],
    )?;
    Ok(())
}
