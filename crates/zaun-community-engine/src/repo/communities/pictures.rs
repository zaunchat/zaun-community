//! `community_pictures`: the icon and banner a community shows its members (specification
//! §8.1 "Community pictures", migration 0034), set by `community.update`. The images are in the
//! expression store by hash, as avatars are.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::command::community::PictureSlot;
use zaun_community_protocol::command::object::Avatar;
use zaun_community_protocol::ids::CommunityId;

use crate::repo::members::profile::picture;
use crate::repo::sql;

/// The picture of `c` in `slot`, if any.
///
/// # Errors
/// SQLite errors.
pub fn get(
    conn: &Connection,
    c: CommunityId,
    slot: PictureSlot,
) -> rusqlite::Result<Option<Avatar>> {
    conn.prepare_cached(
        "SELECT sha3_256, media_type, animated, width, height, size FROM community_pictures \
         WHERE community_id = ?1 AND slot = ?2",
    )?
    .query_row(params![c.as_bytes(), slot.as_str()], picture)
    .optional()
}

/// Makes `p` (or nothing) the picture of `c` in `slot`. The old row is deleted first, so its
/// image goes to the trash when nothing else uses it.
///
/// # Errors
/// SQLite errors.
pub fn set(
    conn: &Connection,
    c: CommunityId,
    slot: PictureSlot,
    p: Option<&Avatar>,
    now: u64,
) -> rusqlite::Result<()> {
    conn.prepare_cached("DELETE FROM community_pictures WHERE community_id = ?1 AND slot = ?2")?
        .execute(params![c.as_bytes(), slot.as_str()])?;
    let Some(p) = p else {
        return Ok(());
    };
    conn.prepare_cached(
        "INSERT INTO community_pictures (community_id, slot, sha3_256, media_type, animated, \
         size, width, height, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )?
    .execute(params![
        c.as_bytes(),
        slot.as_str(),
        p.hash,
        p.mime,
        p.animated,
        sql::int(p.size)?,
        p.width,
        p.height,
        sql::int(now)?,
    ])?;
    Ok(())
}

/// The focus of the banner of `c` (`None`: the middle, or no banner).
///
/// # Errors
/// SQLite errors.
pub fn banner_focus(conn: &Connection, c: CommunityId) -> rusqlite::Result<Option<u8>> {
    Ok(conn
        .prepare_cached(
            "SELECT focus FROM community_pictures WHERE community_id = ?1 AND slot = 'banner'",
        )?
        .query_row(params![c.as_bytes()], |r| r.get::<_, Option<u8>>(0))
        .optional()?
        .flatten())
}

/// Sets the focus of the banner of `c`, if it has one.
///
/// # Errors
/// SQLite errors.
pub fn set_banner_focus(
    conn: &Connection,
    c: CommunityId,
    focus: Option<u8>,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE community_pictures SET focus = ?2 WHERE community_id = ?1 AND slot = 'banner'",
    )?
    .execute(params![c.as_bytes(), focus])?;
    Ok(())
}

/// The size and media type of image `sha3` when a picture of `c` uses it.
///
/// # Errors
/// SQLite errors.
pub fn image(
    conn: &Connection,
    c: CommunityId,
    sha3: &[u8],
) -> rusqlite::Result<Option<(u64, String)>> {
    conn.prepare_cached(
        "SELECT size, media_type FROM community_pictures WHERE community_id = ?1 \
         AND sha3_256 = ?2 LIMIT 1",
    )?
    .query_row(params![c.as_bytes(), sha3], |r| {
        Ok((sql::uint(r, 0)?, r.get(1)?))
    })
    .optional()
}

/// Every image the pictures of `c` use, once each.
///
/// # Errors
/// SQLite errors.
pub fn hashes(conn: &Connection, c: CommunityId) -> rusqlite::Result<Vec<Vec<u8>>> {
    conn.prepare_cached("SELECT DISTINCT sha3_256 FROM community_pictures WHERE community_id = ?1")?
        .query_map([c.as_bytes()], |r| r.get(0))?
        .collect()
}
