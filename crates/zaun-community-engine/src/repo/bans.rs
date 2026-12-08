//! The `bans` table and the ban side effects on invitations and messages (specification
//! §8.3; `schema.md` "A ban is one transaction").

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::command::object::Ban;
use zaun_community_protocol::ids::{BanId, ChannelId, CommunityId, MemberId, MessageId};

use crate::repo::columns::{id, int, uint};

/// A new ban, keyed by the member-key hash.
#[derive(Debug, Clone)]
pub struct NewBan {
    /// The record id returned by `member.ban`.
    pub ban_id: BanId,
    /// The banned member key's hash.
    pub key_hash: [u8; 32],
    /// The banned member.
    pub member: MemberId,
    /// The moderator.
    pub actor: MemberId,
    /// The moderator's reason.
    pub reason: Option<String>,
    /// The moderator's top position now; `None` for the owner (migration 0021).
    pub actor_position: Option<u32>,
}

/// Inserts the ban, replacing an older record of the same key (permanent: no expiry).
///
/// # Errors
/// SQLite errors.
pub fn insert(conn: &Connection, c: CommunityId, ban: &NewBan, now: u64) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO bans (community_id, ban_id, member_key_hash, member_id, actor_member_id, \
         reason, created_at, expires_at, actor_position) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, ?8) \
         ON CONFLICT (community_id, member_key_hash) DO UPDATE SET ban_id = excluded.ban_id, \
         member_id = excluded.member_id, actor_member_id = excluded.actor_member_id, \
         reason = excluded.reason, created_at = excluded.created_at, expires_at = NULL, \
         actor_position = excluded.actor_position",
        params![
            c.as_bytes(),
            ban.ban_id.as_bytes(),
            ban.key_hash,
            ban.member.as_bytes(),
            ban.actor.as_bytes(),
            ban.reason,
            int(now)?,
            ban.actor_position,
        ],
    )?;
    Ok(())
}

/// The banned member of ban `b` and the banning actor's top position then (`None`: the
/// owner), if the record exists.
///
/// # Errors
/// SQLite errors.
pub fn member_of(
    conn: &Connection,
    c: CommunityId,
    b: BanId,
) -> rusqlite::Result<Option<(MemberId, Option<u32>)>> {
    conn.query_row(
        "SELECT member_id, actor_position FROM bans WHERE community_id = ?1 AND ban_id = ?2",
        params![c.as_bytes(), b.as_bytes()],
        |row| {
            let position: Option<i64> = row.get(1)?;
            let position = position.map(|p| u32::try_from(p).unwrap_or(u32::MAX));
            Ok((id(row, 0, MemberId::from_slice)?, position))
        },
    )
    .optional()
}

/// Member `m`'s ban, if it has one.
///
/// # Errors
/// SQLite errors.
pub fn of_member(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
) -> rusqlite::Result<Option<BanId>> {
    conn.query_row(
        "SELECT ban_id FROM bans WHERE community_id = ?1 AND member_id = ?2 \
         ORDER BY created_at DESC LIMIT 1",
        params![c.as_bytes(), m.as_bytes()],
        |row| id(row, 0, BanId::from_slice),
    )
    .optional()
}

/// Deletes ban `b` and moves its member from `banned` to `left` (governance.md §3: nothing is
/// restored; it must pass admission again).
// SPEC: `members.exit_reason` must be set while `left` and has no `unbanned` value; the
// member was removed by a moderator, so it reads `kicked`.
///
/// # Errors
/// SQLite errors.
pub fn unban(conn: &Connection, c: CommunityId, b: BanId, m: MemberId) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM bans WHERE community_id = ?1 AND ban_id = ?2",
        params![c.as_bytes(), b.as_bytes()],
    )?;
    conn.execute(
        "UPDATE members SET state = 'left', exit_reason = 'kicked' \
         WHERE community_id = ?1 AND member_id = ?2 AND state = 'banned'",
        params![c.as_bytes(), m.as_bytes()],
    )?;
    Ok(())
}

/// Up to `limit` ban records of `c` after `after`, by ban id.
///
/// # Errors
/// SQLite errors.
pub fn page(
    conn: &Connection,
    c: CommunityId,
    after: Option<BanId>,
    limit: u32,
) -> rusqlite::Result<Vec<Ban>> {
    let mut stmt = conn.prepare(
        "SELECT b.ban_id, coalesce(m.nickname, ''), b.reason, b.actor_member_id, b.created_at \
         FROM bans b JOIN members m ON m.community_id = b.community_id \
         AND m.member_id = b.member_id \
         WHERE b.community_id = ?1 AND b.ban_id > ?2 ORDER BY b.ban_id LIMIT ?3",
    )?;
    let after = after.map_or([0u8; 16], |a| *a.as_bytes());
    stmt.query_map(params![c.as_bytes(), after, limit], |row| {
        Ok(Ban {
            ban_id: id(row, 0, BanId::from_slice)?,
            display_name: row.get(1)?,
            reason: row.get(2)?,
            actor_id: id(row, 3, MemberId::from_slice)?,
            at: uint(row, 4)?,
        })
    })?
    .collect()
}

/// Revokes every unexpired, unrevoked invitation `creator` made (`creator_banned`).
///
/// # Errors
/// SQLite errors.
pub fn revoke_invites(
    conn: &Connection,
    c: CommunityId,
    creator: MemberId,
    now: u64,
) -> rusqlite::Result<usize> {
    conn.execute(
        "UPDATE invites SET revoked_at = ?3, revoked_reason = 'creator_banned' \
         WHERE community_id = ?1 AND created_by = ?2 AND revoked_at IS NULL \
         AND (expires_at IS NULL OR expires_at > ?3)",
        params![c.as_bytes(), creator.as_bytes(), int(now)?],
    )
}

/// The live messages `author` sent at or after `since`, by channel then sequence.
///
/// # Errors
/// SQLite errors.
pub fn messages_since(
    conn: &Connection,
    c: CommunityId,
    author: MemberId,
    since: u64,
) -> rusqlite::Result<Vec<(ChannelId, MessageId)>> {
    let mut stmt = conn.prepare(
        "SELECT channel_id, message_id FROM messages WHERE community_id = ?1 \
         AND author_member_id = ?2 AND content IS NOT NULL AND created_at >= ?3 \
         ORDER BY channel_id, created_seq",
    )?;
    stmt.query_map(
        params![c.as_bytes(), author.as_bytes(), int(since)?],
        |row| {
            Ok((
                id(row, 0, ChannelId::from_slice)?,
                id(row, 1, MessageId::from_slice)?,
            ))
        },
    )?
    .collect()
}
