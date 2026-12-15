//! The `e2ee_groups`, `e2ee_group_members` and `e2ee_key_packages` tables (specification §8.18,
//! ADR-0023). Nothing here is a secret: public group state and members' public key packages.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};

use crate::repo::sql;

/// An encrypted channel's group as stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupRecord {
    /// The current epoch.
    pub epoch: u64,
    /// `crypto::mls::ds::HostGroup::to_bytes`.
    pub state: Vec<u8>,
    /// The epoch's signed group info.
    pub group_info: Vec<u8>,
}

/// Channel `ch`'s group, if it has one.
///
/// # Errors
/// SQLite errors.
pub fn group(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
) -> rusqlite::Result<Option<GroupRecord>> {
    conn.prepare_cached(
        "SELECT epoch, state, group_info FROM e2ee_groups \
         WHERE community_id = ?1 AND channel_id = ?2",
    )?
    .query_row(params![c.as_bytes(), ch.as_bytes()], |row| {
        Ok(GroupRecord {
            epoch: sql::uint(row, 0)?,
            state: row.get(1)?,
            group_info: row.get(2)?,
        })
    })
    .optional()
}

/// The current epoch of channel `ch`'s group, if it has one.
///
/// # Errors
/// SQLite errors.
pub fn epoch(conn: &Connection, c: CommunityId, ch: ChannelId) -> rusqlite::Result<Option<u64>> {
    conn.prepare_cached(
        "SELECT epoch FROM e2ee_groups WHERE community_id = ?1 AND channel_id = ?2",
    )?
    .query_row(params![c.as_bytes(), ch.as_bytes()], |row| {
        sql::uint(row, 0)
    })
    .optional()
}

/// Writes channel `ch`'s group (inserting or replacing) and its members.
///
/// # Errors
/// SQLite errors.
pub fn put_group(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
    rec: &GroupRecord,
    members: &[(MemberId, u32)],
    now: u64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO e2ee_groups (community_id, channel_id, epoch, state, group_info, updated_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (community_id, channel_id) DO UPDATE SET \
         epoch = excluded.epoch, state = excluded.state, group_info = excluded.group_info, \
         updated_at = excluded.updated_at",
    )?
    .execute(params![
        c.as_bytes(),
        ch.as_bytes(),
        sql::int(rec.epoch)?,
        rec.state,
        rec.group_info,
        sql::int(now)?,
    ])?;
    conn.prepare_cached(
        "DELETE FROM e2ee_group_members WHERE community_id = ?1 AND channel_id = ?2",
    )?
    .execute(params![c.as_bytes(), ch.as_bytes()])?;
    let mut insert = conn.prepare_cached(
        "INSERT INTO e2ee_group_members (community_id, channel_id, member_id, leaf) \
         VALUES (?1, ?2, ?3, ?4)",
    )?;
    for (m, leaf) in members {
        insert.execute(params![c.as_bytes(), ch.as_bytes(), m.as_bytes(), leaf])?;
    }
    Ok(())
}

/// Keeps the ratchet tree of `epoch` for joiners, dropping all but the newest `keep`.
///
/// # Errors
/// SQLite errors.
pub fn put_tree(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
    epoch: u64,
    tree: &[u8],
    keep: u32,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT OR REPLACE INTO e2ee_trees (community_id, channel_id, epoch, tree) \
         VALUES (?1, ?2, ?3, ?4)",
    )?
    .execute(params![c.as_bytes(), ch.as_bytes(), sql::int(epoch)?, tree])?;
    conn.prepare_cached(
        "DELETE FROM e2ee_trees WHERE community_id = ?1 AND channel_id = ?2 AND epoch NOT IN \
         (SELECT epoch FROM e2ee_trees WHERE community_id = ?1 AND channel_id = ?2 \
          ORDER BY epoch DESC LIMIT ?3)",
    )?
    .execute(params![c.as_bytes(), ch.as_bytes(), keep])?;
    Ok(())
}

/// The kept ratchet tree of `epoch`, if any.
///
/// # Errors
/// SQLite errors.
pub fn tree(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
    epoch: u64,
) -> rusqlite::Result<Option<Vec<u8>>> {
    conn.prepare_cached(
        "SELECT tree FROM e2ee_trees WHERE community_id = ?1 AND channel_id = ?2 AND epoch = ?3",
    )?
    .query_row(
        params![c.as_bytes(), ch.as_bytes(), sql::int(epoch)?],
        |row| row.get(0),
    )
    .optional()
}

/// The members of channel `ch`'s group, in leaf order.
///
/// # Errors
/// SQLite errors.
pub fn members(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
) -> rusqlite::Result<Vec<MemberId>> {
    conn.prepare_cached(
        "SELECT member_id FROM e2ee_group_members WHERE community_id = ?1 AND channel_id = ?2 \
         ORDER BY leaf",
    )?
    .query_map(params![c.as_bytes(), ch.as_bytes()], |row| sql::id(row, 0))?
    .collect()
}

/// The encrypted channels whose group `m` is in.
///
/// # Errors
/// SQLite errors.
pub fn groups_of(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
) -> rusqlite::Result<Vec<ChannelId>> {
    conn.prepare_cached(
        "SELECT channel_id FROM e2ee_group_members WHERE community_id = ?1 AND member_id = ?2",
    )?
    .query_map(params![c.as_bytes(), m.as_bytes()], |row| sql::id(row, 0))?
    .collect()
}

/// Stores a key package of `m`. A last-resort package replaces the previous one. One-time
/// packages beyond `held_max` drop the oldest unreserved ones. Returns how many one-time
/// packages `m` now has unreserved.
///
/// # Errors
/// SQLite errors.
pub fn put_key_package(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    bytes: &[u8],
    last_resort: bool,
    held_max: usize,
    now: u64,
) -> rusqlite::Result<u32> {
    if last_resort {
        conn.prepare_cached(
            "DELETE FROM e2ee_key_packages WHERE community_id = ?1 AND member_id = ?2 \
             AND last_resort = 1",
        )?
        .execute(params![c.as_bytes(), m.as_bytes()])?;
    }
    conn.prepare_cached(
        "INSERT OR IGNORE INTO e2ee_key_packages (community_id, member_id, kp_hash, key_package, \
         last_resort, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute(params![
        c.as_bytes(),
        m.as_bytes(),
        content_hash(bytes).as_slice(),
        bytes,
        last_resort,
        sql::int(now)?,
    ])?;
    let held = i64::try_from(held_max).unwrap_or(i64::MAX);
    conn.prepare_cached(
        "DELETE FROM e2ee_key_packages WHERE community_id = ?1 AND member_id = ?2 \
         AND last_resort = 0 AND reserved_for IS NULL AND kp_hash NOT IN ( \
           SELECT kp_hash FROM e2ee_key_packages WHERE community_id = ?1 AND member_id = ?2 \
           AND last_resort = 0 AND reserved_for IS NULL ORDER BY created_at DESC, kp_hash \
           LIMIT ?3)",
    )?
    .execute(params![c.as_bytes(), m.as_bytes(), held])?;
    unreserved(conn, c, m)
}

/// How many one-time key packages of `m` are not set aside.
///
/// # Errors
/// SQLite errors.
pub fn unreserved(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<u32> {
    conn.prepare_cached(
        "SELECT count(*) FROM e2ee_key_packages WHERE community_id = ?1 AND member_id = ?2 \
         AND last_resort = 0 AND reserved_for IS NULL",
    )?
    .query_row(params![c.as_bytes(), m.as_bytes()], |row| row.get(0))
}

/// Whether `m` has a last-resort key package.
///
/// # Errors
/// SQLite errors.
pub fn has_last_resort(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<bool> {
    conn.prepare_cached(
        "SELECT EXISTS (SELECT 1 FROM e2ee_key_packages WHERE community_id = ?1 \
         AND member_id = ?2 AND last_resort = 1)",
    )?
    .query_row(params![c.as_bytes(), m.as_bytes()], |row| row.get(0))
}

/// The key package set aside for adding `m` to channel `ch`'s group: the one already set aside,
/// else the oldest unreserved one-time package (now set aside), else the last-resort one.
/// `None` when `m` has none.
///
/// # Errors
/// SQLite errors.
pub fn reserve(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    ch: ChannelId,
) -> rusqlite::Result<Option<Vec<u8>>> {
    let found = conn
        .prepare_cached(
            "SELECT key_package FROM e2ee_key_packages WHERE community_id = ?1 AND member_id = ?2 \
             AND reserved_for = ?3",
        )?
        .query_row(params![c.as_bytes(), m.as_bytes(), ch.as_bytes()], |row| {
            row.get::<_, Vec<u8>>(0)
        })
        .optional()?;
    if found.is_some() {
        return Ok(found);
    }
    let next = conn
        .prepare_cached(
            "SELECT kp_hash, key_package FROM e2ee_key_packages WHERE community_id = ?1 \
             AND member_id = ?2 AND last_resort = 0 AND reserved_for IS NULL \
             ORDER BY created_at, kp_hash LIMIT 1",
        )?
        .query_row(params![c.as_bytes(), m.as_bytes()], |row| {
            Ok((row.get::<_, Vec<u8>>(0)?, row.get::<_, Vec<u8>>(1)?))
        })
        .optional()?;
    if let Some((hash, bytes)) = next {
        conn.prepare_cached(
            "UPDATE e2ee_key_packages SET reserved_for = ?4 WHERE community_id = ?1 \
             AND member_id = ?2 AND kp_hash = ?3",
        )?
        .execute(params![c.as_bytes(), m.as_bytes(), hash, ch.as_bytes()])?;
        return Ok(Some(bytes));
    }
    conn.prepare_cached(
        "SELECT key_package FROM e2ee_key_packages WHERE community_id = ?1 AND member_id = ?2 \
         AND last_resort = 1",
    )?
    .query_row(params![c.as_bytes(), m.as_bytes()], |row| row.get(0))
    .optional()
}

/// Whether `bytes` is a key package of `m` the host holds (set aside or the last-resort one).
///
/// # Errors
/// SQLite errors.
pub fn holds(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    bytes: &[u8],
) -> rusqlite::Result<bool> {
    conn.prepare_cached(
        "SELECT EXISTS (SELECT 1 FROM e2ee_key_packages WHERE community_id = ?1 \
         AND member_id = ?2 AND kp_hash = ?3)",
    )?
    .query_row(
        params![c.as_bytes(), m.as_bytes(), content_hash(bytes).as_slice()],
        |row| row.get(0),
    )
}

/// A commit used `bytes` to add `m`: a one-time package is deleted (the last-resort one stays).
///
/// # Errors
/// SQLite errors.
pub fn consume(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    bytes: &[u8],
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "DELETE FROM e2ee_key_packages WHERE community_id = ?1 AND member_id = ?2 \
         AND kp_hash = ?3 AND last_resort = 0",
    )?
    .execute(params![
        c.as_bytes(),
        m.as_bytes(),
        content_hash(bytes).as_slice()
    ])?;
    Ok(())
}

/// Releases the key packages set aside for channel `ch` for members not in `keep`, so they can
/// serve another channel.
///
/// # Errors
/// SQLite errors.
pub fn release(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
    keep: &[MemberId],
) -> rusqlite::Result<()> {
    let reserved: Vec<MemberId> = conn
        .prepare_cached(
            "SELECT member_id FROM e2ee_key_packages WHERE community_id = ?1 AND reserved_for = ?2",
        )?
        .query_map(params![c.as_bytes(), ch.as_bytes()], |row| sql::id(row, 0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut clear = conn.prepare_cached(
        "UPDATE e2ee_key_packages SET reserved_for = NULL WHERE community_id = ?1 \
         AND member_id = ?2 AND reserved_for = ?3",
    )?;
    for m in reserved.iter().filter(|m| !keep.contains(m)) {
        clear.execute(params![c.as_bytes(), m.as_bytes(), ch.as_bytes()])?;
    }
    Ok(())
}
