//! The `reports` table (specification §8.10, `schema.md`): insert and reads. Status changes,
//! counters and retention are in [`crate::repo::moderation::report_status`], evidence rows in
//! [`crate::repo::moderation::evidence`], and the category, status and outcome text in
//! [`crate::repo::moderation::report_text`].

use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::command::object::{
    Outcome, ReportCategory, ReportStatus, ReportTarget,
};
use zaun_community_protocol::ids::{CommunityId, MemberId, MessageId, ReportId};

use crate::repo::moderation::{codec as sql, report_text as t};

/// One report row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReportRow {
    /// The id.
    pub id: ReportId,
    /// The reporter.
    pub reporter: MemberId,
    /// The reported member or message.
    pub target: ReportTarget,
    /// The reported member, or the reported message's author.
    pub target_member: MemberId,
    /// The category.
    pub category: ReportCategory,
    /// The reporter's description.
    pub description: Option<String>,
    /// The status.
    pub status: ReportStatus,
    /// The reviewing or resolving moderator.
    pub reviewer: Option<MemberId>,
    /// The outcome, once resolved.
    pub outcome: Option<Outcome>,
    /// The resolution note.
    pub note: Option<String>,
    /// Creation time, ms.
    pub created_at: u64,
    /// Resolution time, ms.
    pub closed_at: Option<u64>,
}

const COLUMNS: &str = "report_id, reporter_member_id, target_kind, target_member_id, \
    target_message_id, category, description, status, reviewer_member_id, outcome, \
    resolution_note, created_at, closed_at";

fn decode(row: &Row<'_>) -> rusqlite::Result<ReportRow> {
    let kind: String = row.get(2)?;
    let target_member: MemberId = sql::id(row, 3)?;
    let message: Option<MessageId> = sql::opt_id(row, 4)?;
    let target = match (kind.as_str(), message) {
        ("message", Some(m)) => ReportTarget::Message(m),
        _ => ReportTarget::Member(target_member),
    };
    let outcome: Option<String> = row.get(9)?;
    Ok(ReportRow {
        id: sql::id(row, 0)?,
        reporter: sql::id(row, 1)?,
        target,
        target_member,
        category: sql::text(row, 5, t::parse_category)?,
        description: row.get(6)?,
        status: sql::text(row, 7, t::parse_status)?,
        reviewer: sql::opt_id(row, 8)?,
        outcome: outcome.as_deref().and_then(t::parse_outcome),
        note: row.get(10)?,
        created_at: sql::uint(row, 11)?,
        closed_at: sql::opt_uint(row, 12)?,
    })
}

/// Inserts `r` (status `open`).
///
/// # Errors
/// SQLite errors.
pub(crate) fn insert(conn: &Connection, c: CommunityId, r: &ReportRow) -> rusqlite::Result<()> {
    let (kind, message) = match r.target {
        ReportTarget::Member(_) => ("member", None),
        ReportTarget::Message(m) => ("message", Some(m)),
    };
    conn.execute(
        "INSERT INTO reports (community_id, report_id, reporter_member_id, target_kind, \
         target_member_id, target_message_id, category, description, status, created_at, \
         updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'open', ?9, ?9)",
        params![
            c.as_bytes(),
            r.id.as_bytes(),
            r.reporter.as_bytes(),
            kind,
            r.target_member.as_bytes(),
            message.as_ref().map(MessageId::as_bytes),
            t::category(r.category),
            r.description,
            sql::int(r.created_at)?,
        ],
    )?;
    Ok(())
}

/// Report `id` of `c`.
///
/// # Errors
/// SQLite errors.
pub(crate) fn get(
    conn: &Connection,
    c: CommunityId,
    id: ReportId,
) -> rusqlite::Result<Option<ReportRow>> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM reports WHERE community_id = ?1 AND report_id = ?2"),
        params![c.as_bytes(), id.as_bytes()],
        decode,
    )
    .optional()
}

/// Up to `limit` reports of `c` in queue order (`created_at`, then id) strictly after
/// `after`, with status `status` if given, leaving out reports whose target is `hide`.
///
/// # Errors
/// SQLite errors.
pub(crate) fn page(
    conn: &Connection,
    c: CommunityId,
    status: Option<ReportStatus>,
    after: Option<(u64, ReportId)>,
    hide: MemberId,
    limit: u32,
) -> rusqlite::Result<Vec<ReportRow>> {
    let (at, id) = match after {
        Some((at, id)) => (sql::int(at)?, Some(id)),
        None => (-1, None),
    };
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM reports WHERE community_id = ?1 AND target_member_id != ?2 \
         AND (?3 IS NULL OR status = ?3) \
         AND (created_at > ?4 OR (created_at = ?4 AND report_id > ?5)) \
         ORDER BY created_at, report_id LIMIT ?6"
    ))?;
    let rows = stmt.query_map(
        params![
            c.as_bytes(),
            hide.as_bytes(),
            status.map(t::status),
            at,
            id.as_ref().map_or(&[][..], |i| &i.as_bytes()[..]),
            limit,
        ],
        decode,
    )?;
    rows.collect()
}
