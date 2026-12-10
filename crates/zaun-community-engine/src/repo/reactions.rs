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

/// Up to `limit` members who reacted to `m` with `emoji`, after `after`, in member-id order.
///
/// # Errors
/// SQLite errors.
pub fn members(
    conn: &Connection,
    c: CommunityId,
    m: MessageId,
    emoji: &str,
    after: Option<MemberId>,
    limit: u32,
) -> rusqlite::Result<Vec<MemberId>> {
    let after = after.map_or([0u8; 16], |a| *a.as_bytes());
    let mut stmt = conn.prepare_cached(
        "SELECT member_id FROM reactions WHERE community_id = ?1 AND message_id = ?2 \
         AND emoji = ?3 AND member_id > ?4 ORDER BY member_id LIMIT ?5",
    )?;
    stmt.query_map(
        params![c.as_bytes(), m.as_bytes(), emoji, after, limit],
        |row| {
            let b: Vec<u8> = row.get(0)?;
            MemberId::from_slice(&b).ok_or_else(|| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Blob,
                    "member id".into(),
                )
            })
        },
    )?
    .collect()
}

/// Removes every reaction on `m` (or every one with `emoji`); returns the removed
/// `(member, emoji)` pairs, oldest reaction first.
///
/// # Errors
/// SQLite errors.
pub fn clear(
    conn: &Connection,
    c: CommunityId,
    m: MessageId,
    emoji: Option<&str>,
) -> rusqlite::Result<Vec<(MemberId, String)>> {
    let mut stmt = conn.prepare_cached(
        "DELETE FROM reactions WHERE community_id = ?1 AND message_id = ?2 \
         AND (?3 IS NULL OR emoji = ?3) RETURNING member_id, emoji, created_at",
    )?;
    let mut out = stmt
        .query_map(params![c.as_bytes(), m.as_bytes(), emoji], |row| {
            let b: Vec<u8> = row.get(0)?;
            let id = MemberId::from_slice(&b).ok_or_else(|| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Blob,
                    "member id".into(),
                )
            })?;
            Ok((row.get::<_, i64>(2)?, id, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // RETURNING gives no order: oldest reaction first, then emoji and member.
    out.sort();
    Ok(out.into_iter().map(|(_, m, e)| (m, e)).collect())
}
