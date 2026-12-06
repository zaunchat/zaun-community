//! `report_evidence` rows (`schema.md`): the host's snapshots of the messages a reporter
//! selected, deleted with their report.

use rusqlite::{Connection, params};
use zaun_community_protocol::command::object::Embed;
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId, MessageId, ReportId};

use crate::repo::messages::{embeds_column, embeds_of};
use crate::service::moderation::mod_codec as sql;

/// One evidence item: a host snapshot of a message the reporter selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EvidenceRow {
    /// The message's channel.
    pub channel: ChannelId,
    /// The message.
    pub message: MessageId,
    /// Its author.
    pub author: MemberId,
    /// The content at report time.
    pub snapshot: Option<String>,
    /// The embeds at report time.
    pub embeds: Vec<Embed>,
    /// The message's creation time, ms.
    pub message_at: u64,
}

/// Inserts evidence item `ordinal` (0–19) of report `id`.
///
/// # Errors
/// SQLite errors.
pub(crate) fn insert(
    conn: &Connection,
    c: CommunityId,
    id: ReportId,
    ordinal: usize,
    e: &EvidenceRow,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO report_evidence (community_id, report_id, ordinal, channel_id, message_id, \
         author_member_id, content_snapshot, message_at, embeds_snapshot) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            c.as_bytes(),
            id.as_bytes(),
            sql::int(ordinal as u64)?,
            e.channel.as_bytes(),
            e.message.as_bytes(),
            e.author.as_bytes(),
            e.snapshot,
            sql::int(e.message_at)?,
            embeds_column(&e.embeds)?,
        ],
    )?;
    Ok(())
}

/// The evidence of report `id`, in the reporter's order.
///
/// # Errors
/// SQLite errors.
pub(crate) fn list(
    conn: &Connection,
    c: CommunityId,
    id: ReportId,
) -> rusqlite::Result<Vec<EvidenceRow>> {
    let mut stmt = conn.prepare(
        "SELECT channel_id, message_id, author_member_id, content_snapshot, message_at, \
         embeds_snapshot \
         FROM report_evidence WHERE community_id = ?1 AND report_id = ?2 ORDER BY ordinal",
    )?;
    let rows = stmt.query_map(params![c.as_bytes(), id.as_bytes()], |row| {
        Ok(EvidenceRow {
            channel: sql::id(row, 0)?,
            message: sql::id(row, 1)?,
            author: sql::id(row, 2)?,
            snapshot: row.get(3)?,
            message_at: sql::uint(row, 4)?,
            embeds: embeds_of(row, 5)?,
        })
    })?;
    rows.collect()
}
