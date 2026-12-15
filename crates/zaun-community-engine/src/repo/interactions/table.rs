//! The `interactions` rows: save, get, the overdue list and expiry.

use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::ids::{
    BotId, ChannelId, CommunityId, InteractionId, MemberId, MessageId,
};

use crate::repo::sql;

/// An `interactions` row, without its community.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteractionRow {
    /// The interaction.
    pub id: InteractionId,
    /// The bot that answers it.
    pub bot_id: BotId,
    /// Who used it.
    pub invoker: MemberId,
    /// Where.
    pub channel_id: ChannelId,
    /// 2–5.
    pub kind: u8,
    /// The command's name (types 2 and 4).
    pub name: Option<String>,
    /// The message holding the component (type 3, and type 5 opened from one).
    pub message_id: Option<MessageId>,
    /// `waiting`, `deferred`, `answered` or `failed`.
    pub state: String,
    /// Created + 3 s.
    pub answer_by: u64,
    /// Created + 15 min.
    pub expires_at: u64,
    /// The channel message of the response, or the synthetic id of an ephemeral one.
    pub original_id: Option<MessageId>,
    /// Whether the original response is ephemeral.
    pub ephemeral: bool,
    /// Follow-ups sent.
    pub followups: u32,
    /// An open modal (`{custom_id, title, components}` JSON), until submitted.
    pub modal: Option<String>,
    /// The ephemeral original response as a message object JSON.
    pub ephemeral_message: Option<String>,
    /// A slash command's shareable options (a JSON array), for `interaction_metadata.options`
    /// (§8.14); `None` for other types, none given, or over the cap.
    pub options: Option<String>,
}

const COLUMNS: &str = "interaction_id, bot_id, invoker_id, channel_id, kind, name, message_id, \
    state, answer_by, expires_at, original_id, ephemeral, followups, modal, ephemeral_message, options";

fn decode(row: &Row<'_>) -> rusqlite::Result<InteractionRow> {
    decode_at(row, 0)
}

/// Decodes the row's columns from `o` on.
fn decode_at(row: &Row<'_>, o: usize) -> rusqlite::Result<InteractionRow> {
    Ok(InteractionRow {
        id: sql::id(row, o)?,
        bot_id: sql::id(row, o + 1)?,
        invoker: sql::id(row, o + 2)?,
        channel_id: sql::id(row, o + 3)?,
        kind: row.get(o + 4)?,
        name: row.get(o + 5)?,
        message_id: sql::opt_id(row, o + 6)?,
        state: row.get(o + 7)?,
        answer_by: sql::uint(row, o + 8)?,
        expires_at: sql::uint(row, o + 9)?,
        original_id: sql::opt_id(row, o + 10)?,
        ephemeral: row.get(o + 11)?,
        followups: row.get(o + 12)?,
        modal: row.get(o + 13)?,
        ephemeral_message: row.get(o + 14)?,
        options: row.get(o + 15)?,
    })
}

/// Inserts or replaces `r`.
///
/// # Errors
/// SQLite errors.
pub fn save(conn: &Connection, c: CommunityId, r: &InteractionRow) -> rusqlite::Result<()> {
    conn.prepare_cached(&format!(
        "INSERT OR REPLACE INTO interactions (community_id, {COLUMNS}) VALUES \
         (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)"
    ))?
    .execute(params![
        c.as_bytes(),
        r.id.as_bytes(),
        r.bot_id.as_bytes(),
        r.invoker.as_bytes(),
        r.channel_id.as_bytes(),
        r.kind,
        r.name,
        r.message_id.as_ref().map(MessageId::as_bytes),
        r.state,
        sql::int(r.answer_by)?,
        sql::int(r.expires_at)?,
        r.original_id.as_ref().map(MessageId::as_bytes),
        r.ephemeral,
        r.followups,
        r.modal,
        r.ephemeral_message,
        r.options,
    ])?;
    Ok(())
}

/// Interaction `id` of `c`.
///
/// # Errors
/// SQLite errors.
pub fn get(
    conn: &Connection,
    c: CommunityId,
    id: InteractionId,
) -> rusqlite::Result<Option<InteractionRow>> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM interactions WHERE community_id = ?1 AND interaction_id = ?2"
    ))?
    .query_row(params![c.as_bytes(), id.as_bytes()], decode)
    .optional()
}

/// The live interaction whose ephemeral original response is message `message` shown to
/// `invoker` in `channel` (its components can be used while the interaction lives).
///
/// # Errors
/// SQLite errors.
pub fn ephemeral_source(
    conn: &Connection,
    c: CommunityId,
    channel: ChannelId,
    invoker: MemberId,
    message: MessageId,
    now: u64,
) -> rusqlite::Result<Option<InteractionRow>> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM interactions WHERE community_id = ?1 AND channel_id = ?2 \
         AND invoker_id = ?3 AND original_id = ?4 AND ephemeral = 1 \
         AND ephemeral_message IS NOT NULL AND expires_at > ?5"
    ))?
    .query_row(
        params![
            c.as_bytes(),
            channel.as_bytes(),
            invoker.as_bytes(),
            message.as_bytes(),
            sql::int(now)?
        ],
        decode,
    )
    .optional()
}

/// Interactions still `waiting` whose answer time passed, host-wide.
///
/// # Errors
/// SQLite errors.
pub fn overdue(
    conn: &Connection,
    now: u64,
) -> rusqlite::Result<Vec<(CommunityId, InteractionRow)>> {
    conn.prepare_cached(&format!(
        "SELECT community_id, {COLUMNS} FROM interactions WHERE state = 'waiting' AND answer_by <= ?1"
    ))?
    .query_map(params![sql::int(now)?], |row| Ok((sql::id(row, 0)?, decode_at(row, 1)?)))?
    .collect()
}

/// Interactions of `external` bots still `waiting` whose `answer_by` is at or before
/// `answer_by`, host-wide, that a deferred response can answer (types 2, 3 and 5; never an
/// autocomplete): the engine defers these itself (specification §8.14).
///
/// # Errors
/// SQLite errors.
pub fn external_waiting(
    conn: &Connection,
    answer_by: u64,
) -> rusqlite::Result<Vec<(CommunityId, InteractionRow)>> {
    conn.prepare_cached(&format!(
        "SELECT community_id, {COLUMNS} FROM interactions WHERE state = 'waiting' \
         AND answer_by <= ?1 AND kind IN (2, 3, 5) AND EXISTS (SELECT 1 FROM bots b \
         WHERE b.community_id = interactions.community_id \
         AND b.bot_id = interactions.bot_id AND b.kind = 'external')"
    ))?
    .query_map(params![sql::int(answer_by)?], |row| {
        Ok((sql::id(row, 0)?, decode_at(row, 1)?))
    })?
    .collect()
}

/// Deletes interactions past their lifetime.
///
/// # Errors
/// SQLite errors.
pub fn delete_expired(conn: &Connection, now: u64) -> rusqlite::Result<usize> {
    conn.prepare_cached("DELETE FROM interactions WHERE expires_at <= ?1")?
        .execute(params![sql::int(now)?])
}
