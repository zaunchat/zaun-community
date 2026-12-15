//! `member_bios` and `member_banners`: a member's bio and banner in its community
//! (specification §8.3 "Profiles", migration 0034). The banner image is in the expression
//! store, shared by hash with avatars, community pictures and expressions; deleting the last
//! row naming a hash trashes the image (a trigger), and the sweep deletes the file once nothing
//! uses it.

use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::command::object::Avatar;
use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::repo::sql;

/// The bio of `(c, m)`, if any.
///
/// # Errors
/// SQLite errors.
pub fn bio(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<Option<String>> {
    conn.prepare_cached("SELECT bio FROM member_bios WHERE community_id = ?1 AND member_id = ?2")?
        .query_row(params![c.as_bytes(), m.as_bytes()], |r| r.get(0))
        .optional()
}

/// Sets (`Some`) or removes the bio of `(c, m)`; `true` when it changed.
///
/// # Errors
/// SQLite errors.
pub fn set_bio(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    text: Option<&str>,
    now: u64,
) -> rusqlite::Result<bool> {
    if bio(conn, c, m)?.as_deref() == text {
        return Ok(false);
    }
    match text {
        None => {
            conn.prepare_cached(
                "DELETE FROM member_bios WHERE community_id = ?1 AND member_id = ?2",
            )?
            .execute(params![c.as_bytes(), m.as_bytes()])?;
        }
        Some(text) => {
            conn.prepare_cached(
                "INSERT OR REPLACE INTO member_bios (community_id, member_id, bio, updated_at) \
                 VALUES (?1, ?2, ?3, ?4)",
            )?
            .execute(params![c.as_bytes(), m.as_bytes(), text, sql::int(now)?])?;
        }
    }
    Ok(true)
}

/// A picture from the columns `sha3_256, media_type, animated, width, height, size`.
pub(crate) fn picture(r: &Row<'_>) -> rusqlite::Result<Avatar> {
    Ok(Avatar {
        hash: r.get(0)?,
        mime: r.get(1)?,
        animated: r.get(2)?,
        width: r.get(3)?,
        height: r.get(4)?,
        size: sql::uint(r, 5)?,
    })
}

/// The banner of `(c, m)`, if any.
///
/// # Errors
/// SQLite errors.
pub fn banner(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<Option<Avatar>> {
    conn.prepare_cached(
        "SELECT sha3_256, media_type, animated, width, height, size FROM member_banners \
         WHERE community_id = ?1 AND member_id = ?2",
    )?
    .query_row(params![c.as_bytes(), m.as_bytes()], picture)
    .optional()
}

/// Makes `b` the banner of `(c, m)`. The old row is deleted first (not replaced), so its
/// image goes to the trash when nothing else uses it.
///
/// # Errors
/// SQLite errors.
pub fn set_banner(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    b: &Avatar,
    now: u64,
) -> rusqlite::Result<()> {
    delete_banner(conn, c, m)?;
    conn.prepare_cached(
        "INSERT INTO member_banners (community_id, member_id, sha3_256, media_type, animated, \
         size, width, height, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )?
    .execute(params![
        c.as_bytes(),
        m.as_bytes(),
        b.hash,
        b.mime,
        b.animated,
        sql::int(b.size)?,
        b.width,
        b.height,
        sql::int(now)?,
    ])?;
    Ok(())
}

/// The banner focus of `(c, m)` (`None`: the middle, or no banner).
///
/// # Errors
/// SQLite errors.
pub fn banner_focus(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
) -> rusqlite::Result<Option<u8>> {
    Ok(conn
        .prepare_cached(
            "SELECT focus FROM member_banners WHERE community_id = ?1 AND member_id = ?2",
        )?
        .query_row(params![c.as_bytes(), m.as_bytes()], |r| {
            r.get::<_, Option<u8>>(0)
        })
        .optional()?
        .flatten())
}

/// Sets the focus of the banner of `(c, m)`; `true` when it changed (`false` too when there
/// is no banner).
///
/// # Errors
/// SQLite errors.
pub fn set_banner_focus(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    focus: Option<u8>,
) -> rusqlite::Result<bool> {
    let n = conn
        .prepare_cached(
            "UPDATE member_banners SET focus = ?3 WHERE community_id = ?1 AND member_id = ?2 \
             AND focus IS NOT ?3",
        )?
        .execute(params![c.as_bytes(), m.as_bytes(), focus])?;
    Ok(n > 0)
}

/// Removes the banner of `(c, m)`; `true` when it had one.
///
/// # Errors
/// SQLite errors.
pub fn delete_banner(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<bool> {
    let n = conn
        .prepare_cached("DELETE FROM member_banners WHERE community_id = ?1 AND member_id = ?2")?
        .execute(params![c.as_bytes(), m.as_bytes()])?;
    Ok(n > 0)
}

/// Drops what a member who is gone (or banned) left of its profile: bio, banner and a staged
/// banner upload.
///
/// # Errors
/// SQLite errors.
pub fn forget(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<()> {
    set_bio(conn, c, m, None, 0)?;
    delete_banner(conn, c, m)?;
    conn.prepare_cached("DELETE FROM banner_uploads WHERE community_id = ?1 AND member_id = ?2")?
        .execute(params![c.as_bytes(), m.as_bytes()])?;
    Ok(())
}

/// The size and media type of image `sha3` when some member banner of `c` uses it.
///
/// # Errors
/// SQLite errors.
pub fn image(
    conn: &Connection,
    c: CommunityId,
    sha3: &[u8],
) -> rusqlite::Result<Option<(u64, String)>> {
    conn.prepare_cached(
        "SELECT size, media_type FROM member_banners WHERE community_id = ?1 AND sha3_256 = ?2 \
         LIMIT 1",
    )?
    .query_row(params![c.as_bytes(), sha3], |r| {
        Ok((sql::uint(r, 0)?, r.get(1)?))
    })
    .optional()
}

/// Every image the member banners of `c` use, once each.
///
/// # Errors
/// SQLite errors.
pub fn hashes(conn: &Connection, c: CommunityId) -> rusqlite::Result<Vec<Vec<u8>>> {
    conn.prepare_cached("SELECT DISTINCT sha3_256 FROM member_banners WHERE community_id = ?1")?
        .query_map([c.as_bytes()], |r| r.get(0))?
        .collect()
}
