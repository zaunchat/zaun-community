//! The `messages` table: durable history with tombstones (specification §8.5).

use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId, MessageId};

pub use super::message_read::{page, reactions};
use super::sql;

/// `messages.flags` bit: the `@everyone` mention was honoured.
pub const FLAG_MENTION_EVERYONE: i64 = 1;

/// A `messages` row, without its community.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageRecord {
    /// The message.
    pub message_id: MessageId,
    /// Its channel.
    pub channel_id: ChannelId,
    /// The `channel_seq` of its `message.created`.
    pub created_seq: u64,
    /// The author.
    pub author: MemberId,
    /// The text; `None` once deleted.
    pub content: Option<String>,
    /// The message it replies to.
    pub reply_to: Option<MessageId>,
    /// [`FLAG_MENTION_EVERYONE`] and future bits.
    pub flags: i64,
    /// The channel's history policy revision at acceptance (ADR-0014).
    pub policy_rev: u64,
    /// Acceptance time.
    pub created_at: u64,
    /// Last edit time.
    pub edited_at: Option<u64>,
}

pub(super) const COLUMNS: &str = "message_id, channel_id, created_seq, author_member_id, content, reply_to, \
    flags, policy_rev, created_at, edited_at";

/// Inserts `rec`.
///
/// # Errors
/// SQLite errors.
pub fn insert(conn: &Connection, c: CommunityId, rec: &MessageRecord) -> rusqlite::Result<()> {
    conn.execute(
        &format!(
            "INSERT INTO messages (community_id, {COLUMNS}) VALUES \
             (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)"
        ),
        params![
            c.as_bytes(),
            rec.message_id.as_bytes(),
            rec.channel_id.as_bytes(),
            sql::int(rec.created_seq)?,
            rec.author.as_bytes(),
            rec.content,
            rec.reply_to.as_ref().map(MessageId::as_bytes),
            rec.flags,
            sql::int(rec.policy_rev)?,
            sql::int(rec.created_at)?,
            sql::opt_int(rec.edited_at)?,
        ],
    )?;
    Ok(())
}

/// Message `m` of community `c`, deleted or not.
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn get(
    conn: &Connection,
    c: CommunityId,
    m: MessageId,
) -> rusqlite::Result<Option<MessageRecord>> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM messages WHERE community_id = ?1 AND message_id = ?2"),
        params![c.as_bytes(), m.as_bytes()],
        decode,
    )
    .optional()
}

/// Replaces the content of a live message.
///
/// # Errors
/// SQLite errors.
pub fn edit(
    conn: &Connection,
    c: CommunityId,
    m: MessageId,
    content: &str,
    now: u64,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE messages SET content = ?3, edited_at = ?4 WHERE community_id = ?1 AND message_id = ?2",
        params![c.as_bytes(), m.as_bytes(), content, sql::int(now)?],
    )?;
    Ok(())
}

/// Turns a message into a tombstone (content removed, `secure_delete` overwrites it).
///
/// # Errors
/// SQLite errors.
pub fn tombstone(
    conn: &Connection,
    c: CommunityId,
    m: MessageId,
    now: u64,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE messages SET content = NULL, deleted_at = ?3 WHERE community_id = ?1 AND message_id = ?2",
        params![c.as_bytes(), m.as_bytes(), sql::int(now)?],
    )?;
    Ok(())
}

pub(super) fn decode(row: &Row<'_>) -> rusqlite::Result<MessageRecord> {
    Ok(MessageRecord {
        message_id: sql::id(row, 0)?,
        channel_id: sql::id(row, 1)?,
        created_seq: sql::uint(row, 2)?,
        author: sql::id(row, 3)?,
        content: row.get(4)?,
        reply_to: sql::opt_id(row, 5)?,
        flags: row.get(6)?,
        policy_rev: sql::uint(row, 7)?,
        created_at: sql::uint(row, 8)?,
        edited_at: sql::opt_uint(row, 9)?,
    })
}
