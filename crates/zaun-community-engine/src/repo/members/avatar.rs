//! `member_avatars`: each member's avatar in its community (specification §8.3, migration
//! 0028). The image is in the expression store, shared by hash with custom emoji and stickers;
//! deleting the last row naming a hash trashes the image (a trigger), and the engine's sweep
//! deletes the file once neither an avatar nor an expression uses it.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::command::object::Avatar;
use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::repo::sql;

/// The avatar of `(c, m)`, if any.
///
/// # Errors
/// SQLite errors.
pub fn get(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<Option<Avatar>> {
    conn.prepare_cached(
        "SELECT sha3_256, media_type, animated, width, height, size FROM member_avatars \
         WHERE community_id = ?1 AND member_id = ?2",
    )?
    .query_row(params![c.as_bytes(), m.as_bytes()], |r| {
        Ok(Avatar {
            hash: r.get(0)?,
            mime: r.get(1)?,
            animated: r.get(2)?,
            width: r.get(3)?,
            height: r.get(4)?,
            size: sql::uint(r, 5)?,
        })
    })
    .optional()
}

/// Makes `a` the avatar of `(c, m)`. The old row is deleted first (not replaced), so its
/// image goes to the trash when nothing else uses it.
///
/// # Errors
/// SQLite errors.
pub fn set(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    a: &Avatar,
    now: u64,
) -> rusqlite::Result<()> {
    delete(conn, c, m)?;
    conn.prepare_cached(
        "INSERT INTO member_avatars (community_id, member_id, sha3_256, media_type, animated, \
         size, width, height, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )?
    .execute(params![
        c.as_bytes(),
        m.as_bytes(),
        a.hash,
        a.mime,
        a.animated,
        sql::int(a.size)?,
        a.width,
        a.height,
        sql::int(now)?,
    ])?;
    Ok(())
}

/// Removes the avatar of `(c, m)` and its staged upload; `true` when it had one.
///
/// # Errors
/// SQLite errors.
pub fn delete(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<bool> {
    let n = conn
        .prepare_cached("DELETE FROM member_avatars WHERE community_id = ?1 AND member_id = ?2")?
        .execute(params![c.as_bytes(), m.as_bytes()])?;
    Ok(n > 0)
}

/// Drops what a member who is gone left of its avatar: the avatar and a staged upload.
///
/// # Errors
/// SQLite errors.
pub fn forget(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<()> {
    delete(conn, c, m)?;
    conn.prepare_cached("DELETE FROM avatar_uploads WHERE community_id = ?1 AND member_id = ?2")?
        .execute(params![c.as_bytes(), m.as_bytes()])?;
    Ok(())
}

/// The size and media type of image `sha3` when some avatar of `c` uses it.
///
/// # Errors
/// SQLite errors.
pub fn image(
    conn: &Connection,
    c: CommunityId,
    sha3: &[u8],
) -> rusqlite::Result<Option<(u64, String)>> {
    conn.prepare_cached(
        "SELECT size, media_type FROM member_avatars WHERE community_id = ?1 AND sha3_256 = ?2 \
         LIMIT 1",
    )?
    .query_row(params![c.as_bytes(), sha3], |r| {
        Ok((sql::uint(r, 0)?, r.get(1)?))
    })
    .optional()
}

/// Every image the avatars of `c` use, once each.
///
/// # Errors
/// SQLite errors.
pub fn hashes(conn: &Connection, c: CommunityId) -> rusqlite::Result<Vec<Vec<u8>>> {
    conn.prepare_cached("SELECT DISTINCT sha3_256 FROM member_avatars WHERE community_id = ?1")?
        .query_map([c.as_bytes()], |r| r.get(0))?
        .collect()
}
