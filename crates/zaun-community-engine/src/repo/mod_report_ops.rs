//! Report status changes, the counters behind the report limits, and report retention
//! (specification §8.10, `schema.md`).

use rusqlite::{Connection, params};
use zaun_community_protocol::command::object::Outcome;
use zaun_community_protocol::ids::{CommunityId, MemberId, ReportId};

use crate::service::moderation::mod_codec as sql;
use crate::service::moderation::mod_report_text as t;

/// Moves report `id` to `reviewing` by `by`.
///
/// # Errors
/// SQLite errors.
pub(crate) fn review(
    conn: &Connection,
    c: CommunityId,
    id: ReportId,
    by: MemberId,
    now: u64,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE reports SET status = 'reviewing', reviewer_member_id = ?3, updated_at = ?4 \
         WHERE community_id = ?1 AND report_id = ?2",
        params![c.as_bytes(), id.as_bytes(), by.as_bytes(), sql::int(now)?],
    )?;
    Ok(())
}

/// Resolves report `id` by `by` with `outcome` and `note`.
///
/// # Errors
/// SQLite errors.
pub(crate) fn resolve(
    conn: &Connection,
    c: CommunityId,
    id: ReportId,
    by: MemberId,
    resolution: (Outcome, Option<&str>),
    now: u64,
) -> rusqlite::Result<()> {
    conn.execute(
        "UPDATE reports SET status = 'resolved', reviewer_member_id = ?3, outcome = ?4, \
         resolution_note = ?5, updated_at = ?6, closed_at = ?6 \
         WHERE community_id = ?1 AND report_id = ?2",
        params![
            c.as_bytes(),
            id.as_bytes(),
            by.as_bytes(),
            t::outcome(resolution.0),
            resolution.1,
            sql::int(now)?
        ],
    )?;
    Ok(())
}

/// The reports `reporter` filed since `since` (count, oldest creation time).
///
/// # Errors
/// SQLite errors.
pub(crate) fn filed_since(
    conn: &Connection,
    c: CommunityId,
    reporter: MemberId,
    since: u64,
) -> rusqlite::Result<(u64, Option<u64>)> {
    conn.query_row(
        "SELECT count(*), min(created_at) FROM reports \
         WHERE community_id = ?1 AND reporter_member_id = ?2 AND created_at > ?3",
        params![c.as_bytes(), reporter.as_bytes(), sql::int(since)?],
        |row| Ok((sql::uint(row, 0)?, sql::opt_uint(row, 1)?)),
    )
}

/// Unresolved reports in `c`, by `reporter` if given.
///
/// # Errors
/// SQLite errors.
pub(crate) fn unresolved(
    conn: &Connection,
    c: CommunityId,
    reporter: Option<MemberId>,
) -> rusqlite::Result<u64> {
    conn.query_row(
        "SELECT count(*) FROM reports WHERE community_id = ?1 AND status != 'resolved' \
         AND (?2 IS NULL OR reporter_member_id = ?2)",
        params![c.as_bytes(), reporter.as_ref().map(MemberId::as_bytes)],
        |row| sql::uint(row, 0),
    )
}

/// Deletes reports resolved before `before`, with their evidence (host-wide, for the timer).
///
/// # Errors
/// SQLite errors.
pub(crate) fn purge(conn: &Connection, before: u64) -> rusqlite::Result<usize> {
    conn.execute(
        "DELETE FROM reports WHERE status = 'resolved' AND closed_at < ?1",
        [sql::int(before)?],
    )
}
