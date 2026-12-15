//! The `messages` rows: the record, insert, get, edit and tombstone.

use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::command::object::{
    Component, Embed, InteractionMetadata, Mentions, MessageKind,
};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId, MessageId};

use crate::repo::sql;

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
    /// The embeds; empty when it has none or once deleted.
    pub embeds: Vec<Embed>,
    /// Protocol message flags (§8.14), distinct from the host's own `flags`.
    pub wire_flags: u32,
    /// Components (bots only); empty when none or once deleted.
    pub components: Vec<Component>,
    /// The interaction this message answers.
    pub interaction_metadata: Option<Box<InteractionMetadata>>,
    /// The mentions the host honoured. On insert `everyone` sets [`FLAG_MENTION_EVERYONE`];
    /// on read it comes from that bit.
    pub mentions: Mentions,
    /// A system message's kind (§8.5); [`MessageKind::Default`] for an ordinary one.
    pub kind: MessageKind,
    /// The message a system message is about.
    pub reference: Option<MessageId>,
    /// Encrypted channels (ADR-0023): the MLS application message as sealed, and its epoch;
    /// `content` is then `""`. `None` for an ordinary message and once deleted.
    pub sealed: Option<(Vec<u8>, u64)>,
}

pub(crate) const COLUMNS: &str = "message_id, channel_id, created_seq, author_member_id, content, reply_to, \
    flags, policy_rev, created_at, edited_at, embeds, wire_flags, components, interaction_metadata, mentions, \
    kind, reference, sealed, epoch";

/// The `embeds` column: a JSON array, NULL when there are none.
pub(crate) fn embeds_column(embeds: &[Embed]) -> rusqlite::Result<Option<String>> {
    if embeds.is_empty() {
        return Ok(None);
    }
    serde_json::to_string(embeds)
        .map(Some)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

/// Reads the `embeds` column at `idx`.
pub(crate) fn embeds_of(row: &Row<'_>, idx: usize) -> rusqlite::Result<Vec<Embed>> {
    let text: Option<String> = row.get(idx)?;
    text.map_or(Ok(Vec::new()), |t| {
        serde_json::from_str(&t)
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(idx, Type::Text, Box::new(e)))
    })
}

/// Inserts `rec`.
///
/// # Errors
/// SQLite errors.
pub fn insert(conn: &Connection, c: CommunityId, rec: &MessageRecord) -> rusqlite::Result<()> {
    conn.prepare_cached(&format!(
        "INSERT INTO messages (community_id, {COLUMNS}) VALUES \
             (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, \
             ?19, ?20)"
    ))?
    .execute(params![
        c.as_bytes(),
        rec.message_id.as_bytes(),
        rec.channel_id.as_bytes(),
        sql::int(rec.created_seq)?,
        rec.author.as_bytes(),
        rec.content,
        rec.reply_to.as_ref().map(MessageId::as_bytes),
        crate::repo::messages::mentions::flags_with(rec.flags, &rec.mentions),
        sql::int(rec.policy_rev)?,
        sql::int(rec.created_at)?,
        sql::opt_int(rec.edited_at)?,
        embeds_column(&rec.embeds)?,
        i64::from(rec.wire_flags),
        crate::repo::messages::parts::components_column(&rec.components)?,
        crate::repo::messages::parts::metadata_column(rec.interaction_metadata.as_deref())?,
        crate::repo::messages::mentions::mentions_column(&rec.mentions)?,
        rec.kind.as_stored(),
        rec.reference.as_ref().map(MessageId::as_bytes),
        rec.sealed.as_ref().map(|(s, _)| s.as_slice()),
        sql::opt_int(rec.sealed.as_ref().map(|(_, e)| *e))?,
    ])?;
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
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM messages WHERE community_id = ?1 AND message_id = ?2"
    ))?
    .query_row(params![c.as_bytes(), m.as_bytes()], decode)
    .optional()
}

/// Replaces a sealed message's sealed body (an edit in an encrypted channel, ADR-0023).
///
/// # Errors
/// SQLite errors.
pub fn edit_sealed(
    conn: &Connection,
    c: CommunityId,
    m: MessageId,
    sealed: &[u8],
    epoch: u64,
    now: u64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE messages SET sealed = ?3, epoch = ?4, edited_at = ?5 \
         WHERE community_id = ?1 AND message_id = ?2",
    )?
    .execute(params![
        c.as_bytes(),
        m.as_bytes(),
        sealed,
        sql::int(epoch)?,
        sql::int(now)?
    ])?;
    Ok(())
}

/// Replaces the content of a live message, and its embeds when `embeds` is given.
///
/// # Errors
/// SQLite errors.
pub fn edit(
    conn: &Connection,
    c: CommunityId,
    m: MessageId,
    content: &str,
    embeds: Option<&[Embed]>,
    now: u64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE messages SET content = ?3, edited_at = ?4 \
         WHERE community_id = ?1 AND message_id = ?2",
    )?
    .execute(params![c.as_bytes(), m.as_bytes(), content, sql::int(now)?])?;
    if let Some(embeds) = embeds {
        conn.prepare_cached(
            "UPDATE messages SET embeds = ?3 WHERE community_id = ?1 AND message_id = ?2",
        )?
        .execute(params![c.as_bytes(), m.as_bytes(), embeds_column(embeds)?])?;
    }
    Ok(())
}

/// Turns a message into a tombstone (content, embeds, components, mentions, the interaction
/// it answered and its protocol flags removed; `secure_delete` overwrites them), and rewrites
/// its stored `message.created` and `message.updated` events as `message.deleted`
/// ([`message_events::redact`](crate::repo::messages::events::redact)), so no path that deletes a
/// message leaves its text in the event log.
///
/// # Errors
/// SQLite errors.
pub fn tombstone(
    conn: &Connection,
    c: CommunityId,
    m: MessageId,
    now: u64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE messages SET content = NULL, embeds = NULL, components = NULL, mentions = NULL, \
         interaction_metadata = NULL, wire_flags = 0, sealed = NULL, epoch = NULL, deleted_at = ?3 \
         WHERE community_id = ?1 AND message_id = ?2",
    )?
    .execute(params![c.as_bytes(), m.as_bytes(), sql::int(now)?])?;
    crate::repo::messages::events::redact(conn, c, m)?;
    Ok(())
}

pub(crate) fn decode(row: &Row<'_>) -> rusqlite::Result<MessageRecord> {
    let flags: i64 = row.get(6)?;
    Ok(MessageRecord {
        message_id: sql::id(row, 0)?,
        channel_id: sql::id(row, 1)?,
        created_seq: sql::uint(row, 2)?,
        author: sql::id(row, 3)?,
        content: row.get(4)?,
        reply_to: sql::opt_id(row, 5)?,
        flags,
        policy_rev: sql::uint(row, 7)?,
        created_at: sql::uint(row, 8)?,
        edited_at: sql::opt_uint(row, 9)?,
        embeds: embeds_of(row, 10)?,
        wire_flags: crate::repo::messages::parts::flags_of(row, 11)?,
        components: crate::repo::messages::parts::components_of(row, 12)?,
        interaction_metadata: crate::repo::messages::parts::metadata_of(row, 13)?,
        mentions: crate::repo::messages::mentions::mentions_of(row, 14, flags)?,
        kind: MessageKind::from_stored(row.get::<_, Option<String>>(15)?.as_deref()),
        reference: sql::opt_id(row, 16)?,
        sealed: match row.get::<_, Option<Vec<u8>>>(17)? {
            Some(s) => Some((s, sql::opt_uint(row, 18)?.unwrap_or(0))),
            None => None,
        },
    })
}
