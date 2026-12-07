//! Relay-only attachment rows (migration 0023): the sealed sender description, the expiry,
//! and keeping one.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::ids::{AttachmentId, CommunityId, MemberId};
use zeroize::Zeroizing;

use super::{AttachmentRecord, COLUMNS, decode};
use crate::db::secrets::{SEAL, UNSEAL};
use crate::repo::sql;

/// The associated-data label that binds a sealed description to its row.
pub(super) const LABEL: &str = "attachment_sender";

/// Records a relay-only upload (`relay`, on no message, removed at `rec.deadline` unless
/// posted), its sender description sealed under the host secret.
///
/// # Errors
/// SQLite errors (also a missing seal function).
pub fn insert_relay(
    conn: &Connection,
    rec: &AttachmentRecord,
    sender: &str,
    now: u64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(&format!(
        "INSERT INTO attachments (community_id, attachment_id, channel_id, uploader_id, \
         file_name, media_type, size, sha3_256, state, deadline_at, created_at, expires_at, \
         relay_sender_sealed, width, height, duration_ms, preview) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'relay', ?9, ?10, ?11, \
         {SEAL}('{LABEL}', ?1, ?2, '', CAST(?12 AS BLOB)), ?13, ?14, ?15, ?16)"
    ))?
    .execute(params![
        rec.community.as_bytes(),
        rec.id.as_bytes(),
        rec.channel.as_bytes(),
        rec.uploader.as_bytes(),
        rec.name,
        rec.mime,
        sql::int(rec.size)?,
        rec.sha3_256.as_slice(),
        sql::opt_int(rec.deadline)?,
        sql::int(now)?,
        sql::opt_int(rec.expires_at)?,
        sender,
        rec.media.width,
        rec.media.height,
        rec.media.duration_ms,
        rec.media.preview,
    ])?;
    Ok(())
}

/// The sender description of a `relay` row, opened.
///
/// # Errors
/// SQLite errors, or a description that does not open under this host's key.
pub fn sender(
    conn: &Connection,
    c: CommunityId,
    a: AttachmentId,
) -> rusqlite::Result<Option<Zeroizing<String>>> {
    let opened: Option<Option<Vec<u8>>> = conn
        .prepare_cached(&format!(
            "SELECT {UNSEAL}('{LABEL}', community_id, attachment_id, '', relay_sender_sealed) \
             FROM attachments WHERE community_id = ?1 AND attachment_id = ?2 AND state = 'relay'"
        ))?
        .query_row(params![c.as_bytes(), a.as_bytes()], |r| r.get(0))
        .optional()?;
    Ok(opened.flatten().map(text))
}

/// Opened bytes as text; a description is ASCII, so nothing is lost.
pub(super) fn text(bytes: Vec<u8>) -> Zeroizing<String> {
    let bytes = Zeroizing::new(bytes);
    Zeroizing::new(String::from_utf8_lossy(&bytes).into_owned())
}

/// Relay rows whose `expires_at` passed, oldest first.
///
/// # Errors
/// SQLite errors.
pub fn due_expiry(
    conn: &Connection,
    now: u64,
    limit: usize,
) -> rusqlite::Result<Vec<AttachmentRecord>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM attachments WHERE state = 'relay' AND expires_at <= ?1 \
         ORDER BY expires_at LIMIT ?2"
    ))?;
    let rows = stmt.query_map(
        params![sql::int(now)?, i64::try_from(limit).unwrap_or(i64::MAX)],
        decode,
    )?;
    rows.collect()
}

/// The earliest relay expiry, if any.
///
/// # Errors
/// SQLite errors.
pub fn next_expiry(conn: &Connection) -> rusqlite::Result<Option<u64>> {
    let n: Option<i64> = conn
        .prepare_cached("SELECT min(expires_at) FROM attachments WHERE state = 'relay'")?
        .query_row([], |r| r.get(0))?;
    Ok(n.and_then(|n| u64::try_from(n).ok()))
}

/// A relay row is `expired`: its description is forgotten, and a keep in progress ends.
/// `at` is when it ended (its `expires_at`, or earlier when the servers lost the file).
///
/// # Errors
/// SQLite errors.
pub fn expire(
    conn: &Connection,
    c: CommunityId,
    a: AttachmentId,
    at: u64,
) -> rusqlite::Result<bool> {
    let n = conn
        .prepare_cached(
            "UPDATE attachments SET state = 'expired', expires_at = min(expires_at, ?3), \
             relay_sender = NULL, relay_sender_sealed = NULL, accepted = 0, keeper_id = NULL \
             WHERE community_id = ?1 AND attachment_id = ?2 AND state = 'relay'",
        )?
        .execute(params![c.as_bytes(), a.as_bytes(), sql::int(at)?])?;
    Ok(n == 1)
}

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
