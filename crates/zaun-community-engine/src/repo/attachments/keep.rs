//! Keeping a relay-only attachment (migration 0023): the host fetches it for a keeper, then it
//! is kept for good, or stays relay-only.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::ids::{AttachmentId, CommunityId, MemberId};

/// The host starts fetching a relay row to keep it, for `keeper`; false when it is not
/// `relay` or a keep runs already.
///
/// # Errors
/// SQLite errors.
pub fn start_keep(
    conn: &Connection,
    c: CommunityId,
    a: AttachmentId,
    keeper: MemberId,
) -> rusqlite::Result<bool> {
    let n = conn
        .prepare_cached(
            "UPDATE attachments SET accepted = 1, keeper_id = ?3 WHERE community_id = ?1 \
             AND attachment_id = ?2 AND state = 'relay' AND accepted = 0",
        )?
        .execute(params![c.as_bytes(), a.as_bytes(), keeper.as_bytes()])?;
    Ok(n == 1)
}

/// Who asked to keep a relay row the host is fetching.
///
/// # Errors
/// SQLite errors.
pub fn keeper(
    conn: &Connection,
    c: CommunityId,
    a: AttachmentId,
) -> rusqlite::Result<Option<MemberId>> {
    let id: Option<Option<Vec<u8>>> = conn
        .prepare_cached(
            "SELECT keeper_id FROM attachments WHERE community_id = ?1 AND attachment_id = ?2 \
             AND state = 'relay' AND accepted = 1",
        )?
        .query_row(params![c.as_bytes(), a.as_bytes()], |r| r.get(0))
        .optional()?;
    Ok(id.flatten().and_then(|b| MemberId::from_slice(&b)))
}

/// The fetched file checked out: the row is kept (`stored`) for good, and its description
/// forgotten.
///
/// # Errors
/// SQLite errors.
pub fn kept(conn: &Connection, c: CommunityId, a: AttachmentId) -> rusqlite::Result<bool> {
    let n = conn
        .prepare_cached(
            "UPDATE attachments SET state = 'stored', expires_at = NULL, relay_sender = NULL, \
             relay_sender_sealed = NULL, accepted = 0, keeper_id = NULL \
             WHERE community_id = ?1 AND attachment_id = ?2 AND state = 'relay' AND accepted = 1",
        )?
        .execute(params![c.as_bytes(), a.as_bytes()])?;
    Ok(n == 1)
}

/// Fetching a relay row to keep it failed: it stays relay-only.
///
/// # Errors
/// SQLite errors.
pub fn keep_failed(conn: &Connection, c: CommunityId, a: AttachmentId) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE attachments SET accepted = 0, keeper_id = NULL \
         WHERE community_id = ?1 AND attachment_id = ?2 AND state = 'relay'",
    )?
    .execute(params![c.as_bytes(), a.as_bytes()])?;
    Ok(())
}

/// At open: no fetch survives a restart, so a keep under way ends; the keeper may ask again.
///
/// # Errors
/// SQLite errors.
pub fn reset_keeps(conn: &Connection) -> rusqlite::Result<usize> {
    conn.prepare_cached(
        "UPDATE attachments SET accepted = 0, keeper_id = NULL \
         WHERE state = 'relay' AND accepted = 1",
    )?
    .execute([])
}
