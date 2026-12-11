//! Attachment rows, the trash of files to remove, and the download slots (migrations 0002,
//! 0023).

mod keep;
mod relay;
mod trash;

pub use keep::{keep_failed, keeper, kept, reset_keeps, start_keep};
pub use relay::{due_expiry, expire, insert_relay, next_expiry, sender};
pub use trash::{Trashed, take_trash};

use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::command::object::{Attachment, Availability, MediaHints};
use zaun_community_protocol::ids::{AttachmentId, ChannelId, CommunityId, MemberId, MessageId};

use crate::repo::sql;

/// What the host holds of an attachment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// A kept upload, declared; the file has not arrived.
    Receiving,
    /// Kept: the host holds the checked bytes.
    Stored,
    /// Relay-only: the host holds the upload's sealed sender description, until `expires_at`.
    Relay,
    /// Relay-only, past `expires_at`: the description is gone.
    Expired,
}

impl State {
    fn from_sql(s: &str) -> Self {
        match s {
            "stored" => Self::Stored,
            "relay" => Self::Relay,
            "expired" => Self::Expired,
            _ => Self::Receiving,
        }
    }
}

/// One `attachments` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentRecord {
    /// The community.
    pub community: CommunityId,
    /// The attachment.
    pub id: AttachmentId,
    /// The channel it was uploaded to.
    pub channel: ChannelId,
    /// Who uploaded it.
    pub uploader: MemberId,
    /// Its message, once attached.
    pub message: Option<MessageId>,
    /// The declared file name.
    pub name: String,
    /// The declared media type.
    pub mime: String,
    /// The declared size.
    pub size: u64,
    /// The declared SHA3-256.
    pub sha3_256: [u8; 32],
    /// Receiving or stored.
    pub state: State,
    /// Whether the host asked its transport to receive the file.
    pub accepted: bool,
    /// When a receiving or unattached row is removed.
    pub deadline: Option<u64>,
    /// A relay-only attachment's end: when the host stops serving it.
    pub expires_at: Option<u64>,
    /// The uploader's media hints.
    pub media: MediaHints,
}

impl AttachmentRecord {
    /// The wire object (§8.5), its availability from the state.
    #[must_use]
    pub fn object(&self) -> Attachment {
        self.object_as(match self.state {
            State::Receiving | State::Stored => Availability::Stored,
            State::Relay => Availability::Relay,
            State::Expired => Availability::Expired,
        })
    }

    /// The wire object with `availability`.
    #[must_use]
    pub fn object_as(&self, availability: Availability) -> Attachment {
        Attachment {
            attachment_id: self.id,
            name: self.name.clone(),
            size: self.size,
            mime: self.mime.clone(),
            sha3_256: self.sha3_256.to_vec(),
            availability,
            expires_at: self.expires_at,
            failure: None,
            media: self.media.clone(),
        }
    }
}

const COLUMNS: &str = "community_id, attachment_id, channel_id, uploader_id, message_id, \
    file_name, media_type, size, sha3_256, state, accepted, deadline_at, expires_at, width, height, \
    duration_ms, preview";

fn decode(row: &Row<'_>) -> rusqlite::Result<AttachmentRecord> {
    let state: String = row.get(9)?;
    Ok(AttachmentRecord {
        community: sql::id(row, 0)?,
        id: sql::id(row, 1)?,
        channel: sql::id(row, 2)?,
        uploader: sql::id(row, 3)?,
        message: sql::opt_id(row, 4)?,
        name: row.get(5)?,
        mime: row.get(6)?,
        size: sql::uint(row, 7)?,
        sha3_256: sql::array(row, 8)?,
        state: State::from_sql(&state),
        accepted: row.get::<_, i64>(10)? != 0,
        deadline: sql::opt_uint(row, 11)?,
        expires_at: sql::opt_uint(row, 12)?,
        media: MediaHints {
            width: opt_u32(row, 13)?,
            height: opt_u32(row, 14)?,
            duration_ms: opt_u32(row, 15)?,
            preview: row.get(16)?,
        },
    })
}

fn opt_u32(row: &Row<'_>, idx: usize) -> rusqlite::Result<Option<u32>> {
    Ok(sql::opt_uint(row, idx)?.and_then(|n| u32::try_from(n).ok()))
}

/// Records a declared upload (`receiving`, on no message, removed at `deadline`).
///
/// # Errors
/// SQLite errors.
pub fn insert_upload(conn: &Connection, rec: &AttachmentRecord, now: u64) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO attachments (community_id, attachment_id, channel_id, uploader_id, \
         file_name, media_type, size, sha3_256, state, deadline_at, created_at, width, height, \
         duration_ms, preview) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'receiving', ?9, ?10, ?11, ?12, ?13, ?14)",
    )?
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
        rec.media.width,
        rec.media.height,
        rec.media.duration_ms,
        rec.media.preview,
    ])?;
    Ok(())
}

/// One row.
///
/// # Errors
/// SQLite errors.
pub fn get(
    conn: &Connection,
    c: CommunityId,
    a: AttachmentId,
) -> rusqlite::Result<Option<AttachmentRecord>> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM attachments WHERE community_id = ?1 AND attachment_id = ?2"
    ))?
    .query_row(params![c.as_bytes(), a.as_bytes()], decode)
    .optional()
}

/// The attachments of message `m`, in order.
///
/// # Errors
/// SQLite errors.
pub fn of_message(
    conn: &Connection,
    c: CommunityId,
    m: MessageId,
) -> rusqlite::Result<Vec<AttachmentRecord>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM attachments WHERE community_id = ?1 AND message_id = ?2 \
         ORDER BY position"
    ))?;
    let rows = stmt.query_map(params![c.as_bytes(), m.as_bytes()], decode)?;
    rows.collect()
}

/// Bytes of kept files the community holds or is receiving (its quota use); relay-only
/// files cost the host nothing but a description and count only once it fetches one to keep.
///
/// # Errors
/// SQLite errors.
pub fn bytes_used(conn: &Connection, c: CommunityId) -> rusqlite::Result<u64> {
    let n: i64 = conn
        .prepare_cached(
            "SELECT coalesce(sum(size), 0) FROM attachments WHERE community_id = ?1 \
             AND (state IN ('receiving', 'stored') OR (state = 'relay' AND accepted = 1))",
        )?
        .query_row([c.as_bytes()], |r| r.get(0))?;
    Ok(u64::try_from(n).unwrap_or(0))
}

/// Transfers in progress host-wide: kept uploads not yet stored, relay files the host fetches
/// to keep, and downloads being sent.
///
/// # Errors
/// SQLite errors.
pub fn transfers(conn: &Connection) -> rusqlite::Result<u64> {
    let n: i64 = conn
        .prepare_cached(
            "SELECT (SELECT count(*) FROM attachments WHERE state = 'receiving' \
                OR (state = 'relay' AND accepted = 1)) \
              + (SELECT count(*) FROM attachment_sends)",
        )?
        .query_row([], |r| r.get(0))?;
    Ok(u64::try_from(n).unwrap_or(0))
}

/// Kept uploads of member `m` in progress (awaiting or receiving their file), and the
/// soonest deadline among them.
///
/// # Errors
/// SQLite errors.
pub fn receiving(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
) -> rusqlite::Result<(u64, Option<u64>)> {
    let (n, next): (i64, Option<i64>) = conn
        .prepare_cached(
            "SELECT count(*), min(deadline_at) FROM attachments \
             WHERE community_id = ?1 AND uploader_id = ?2 AND state = 'receiving'",
        )?
        .query_row(params![c.as_bytes(), m.as_bytes()], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    Ok((
        u64::try_from(n).unwrap_or(0),
        next.and_then(|v| u64::try_from(v).ok()),
    ))
}

/// Ends the uploads of member `m` still awaiting their file (none offered yet): their
/// deadline becomes `now`, so the next deadline pass removes them and tells the member. For
/// a member whose last connection closed: nothing can offer those files any more.
///
/// # Errors
/// SQLite errors.
pub fn abandon_waiting(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    now: u64,
) -> rusqlite::Result<usize> {
    conn.prepare_cached(
        "UPDATE attachments SET deadline_at = ?3 WHERE community_id = ?1 AND uploader_id = ?2 \
         AND state = 'receiving' AND accepted = 0 AND deadline_at > ?3",
    )?
    .execute(params![c.as_bytes(), m.as_bytes(), sql::int(now)?])
}

/// Downloads being sent to member `m`.
///
/// # Errors
/// SQLite errors.
pub fn member_sends(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<u64> {
    let n: i64 = conn
        .prepare_cached(
            "SELECT count(*) FROM attachment_sends WHERE community_id = ?1 AND member_id = ?2",
        )?
        .query_row(params![c.as_bytes(), m.as_bytes()], |r| r.get(0))?;
    Ok(u64::try_from(n).unwrap_or(0))
}

/// Marks a receiving row as being received; false when it was not waiting for its file.
///
/// # Errors
/// SQLite errors.
pub fn accept(conn: &Connection, c: CommunityId, a: AttachmentId) -> rusqlite::Result<bool> {
    let n = conn
        .prepare_cached(
            "UPDATE attachments SET accepted = 1 WHERE community_id = ?1 AND attachment_id = ?2 \
         AND state = 'receiving' AND accepted = 0",
        )?
        .execute(params![c.as_bytes(), a.as_bytes()])?;
    Ok(n == 1)
}

/// A received file checked out: `stored`, to be attached before `deadline`.
///
/// # Errors
/// SQLite errors.
pub fn store(
    conn: &Connection,
    c: CommunityId,
    a: AttachmentId,
    deadline: u64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE attachments SET state = 'stored', accepted = 0, deadline_at = ?3 \
         WHERE community_id = ?1 AND attachment_id = ?2 AND state = 'receiving'",
    )?
    .execute(params![c.as_bytes(), a.as_bytes(), sql::int(deadline)?])?;
    Ok(())
}

/// Puts a stored or relay-only, unattached row on message `m` at `position`.
///
/// # Errors
/// SQLite errors.
pub fn attach(
    conn: &Connection,
    c: CommunityId,
    a: AttachmentId,
    m: MessageId,
    position: usize,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE attachments SET message_id = ?3, position = ?4, deadline_at = NULL \
         WHERE community_id = ?1 AND attachment_id = ?2 AND state IN ('stored', 'relay') \
         AND message_id IS NULL",
    )?
    .execute(params![
        c.as_bytes(),
        a.as_bytes(),
        m.as_bytes(),
        i64::try_from(position).unwrap_or(i64::MAX)
    ])?;
    Ok(())
}

/// Deletes a row (its file goes to the trash).
///
/// # Errors
/// SQLite errors.
pub fn delete(conn: &Connection, c: CommunityId, a: AttachmentId) -> rusqlite::Result<()> {
    conn.prepare_cached("DELETE FROM attachments WHERE community_id = ?1 AND attachment_id = ?2")?
        .execute(params![c.as_bytes(), a.as_bytes()])?;
    Ok(())
}

/// Rows whose deadline passed: uploads that never arrived and stored files never attached.
///
/// # Errors
/// SQLite errors.
pub fn due(conn: &Connection, now: u64, limit: usize) -> rusqlite::Result<Vec<AttachmentRecord>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM attachments WHERE deadline_at IS NOT NULL AND deadline_at <= ?1 \
         ORDER BY deadline_at LIMIT ?2"
    ))?;
    let rows = stmt.query_map(
        params![sql::int(now)?, i64::try_from(limit).unwrap_or(i64::MAX)],
        decode,
    )?;
    rows.collect()
}

/// The earliest deadline, if any.
///
/// # Errors
/// SQLite errors.
pub fn next_deadline(conn: &Connection) -> rusqlite::Result<Option<u64>> {
    let n: Option<i64> = conn
        .prepare_cached("SELECT min(deadline_at) FROM attachments WHERE deadline_at IS NOT NULL")?
        .query_row([], |r| r.get(0))?;
    Ok(n.and_then(|n| u64::try_from(n).ok()))
}

/// A download started to connection `conn_ref`.
///
/// # Errors
/// SQLite errors.
pub fn add_send(
    conn: &Connection,
    c: CommunityId,
    a: AttachmentId,
    conn_ref: &str,
    m: MemberId,
    now: u64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT OR REPLACE INTO attachment_sends \
         (community_id, attachment_id, conn_ref, member_id, started_at) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?
    .execute(params![
        c.as_bytes(),
        a.as_bytes(),
        conn_ref,
        m.as_bytes(),
        sql::int(now)?
    ])?;
    Ok(())
}

/// A download ended (sent or failed).
///
/// # Errors
/// SQLite errors.
pub fn end_send(
    conn: &Connection,
    c: CommunityId,
    a: AttachmentId,
    conn_ref: &str,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "DELETE FROM attachment_sends WHERE community_id = ?1 AND attachment_id = ?2 \
         AND conn_ref = ?3",
    )?
    .execute(params![c.as_bytes(), a.as_bytes(), conn_ref])?;
    Ok(())
}

/// Frees download slots older than `before` (a transport that never reported back).
///
/// # Errors
/// SQLite errors.
pub fn expire_sends(conn: &Connection, before: u64) -> rusqlite::Result<usize> {
    conn.prepare_cached("DELETE FROM attachment_sends WHERE started_at < ?1")?
        .execute([sql::int(before)?])
}

/// At open: no download survives a restart, so its slot is freed. An upload the host was
/// receiving stays until its deadline, which removes it and tells the uploader.
///
/// # Errors
/// SQLite errors.
pub fn reset_sends(conn: &Connection) -> rusqlite::Result<()> {
    conn.prepare_cached("DELETE FROM attachment_sends")?
        .execute([])?;
    Ok(())
}
