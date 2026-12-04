//! `member_settings`, and a bot's state and grants as DMs need them.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::command::object::Grants;
use zaun_community_protocol::ids::{CommunityId, MemberId};

/// Whether bots may open DMs with `m` (default true).
///
/// # Errors
/// SQLite errors.
pub fn dms_from_bots(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<bool> {
    conn.prepare_cached(
        "SELECT dms_from_bots FROM member_settings WHERE community_id = ?1 AND member_id = ?2",
    )?
    .query_row(params![c.as_bytes(), m.as_bytes()], |r| r.get::<_, bool>(0))
    .optional()
    .map(|v| v.unwrap_or(true))
}

/// Sets whether bots may open DMs with `m`.
///
/// # Errors
/// SQLite errors.
pub fn set_dms_from_bots(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    allow: bool,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO member_settings (community_id, member_id, dms_from_bots) VALUES (?1, ?2, ?3) \
         ON CONFLICT (community_id, member_id) DO UPDATE SET dms_from_bots = excluded.dms_from_bots",
    )?
    .execute(params![c.as_bytes(), m.as_bytes(), allow])?;
    Ok(())
}

/// The state (`enabled`, …) and effective grants of the bot that member `m` is, if it is one.
///
/// # Errors
/// SQLite errors; grants that do not decode read as none.
pub fn bot_grants(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
) -> rusqlite::Result<Option<(String, Grants)>> {
    conn.prepare_cached(
        "SELECT state, grants FROM bots WHERE community_id = ?1 AND member_id = ?2",
    )?
    .query_row(params![c.as_bytes(), m.as_bytes()], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })
    .optional()
    .map(|row| {
        row.map(|(state, grants)| (state, serde_json::from_str(&grants).unwrap_or_default()))
    })
}
