//! The `lockdowns` table (specification §8.10, `schema.md`): at most one open row per
//! community (`ended_at IS NULL`); ended rows are history. Rows written here read back
//! identically through `repo::audit::active_lockdown`, which the resolver uses. Ending,
//! expiry lookups and retention are in [`crate::repo::moderation::lockdown_expiry`].

use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::ids::{CommunityId, LockdownId, MemberId};
use zaun_community_protocol::permissions::LockdownRestrictions as L;

use crate::repo::moderation::codec as sql;

/// One lockdown row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LockdownRow {
    /// The id.
    pub id: LockdownId,
    /// The named restrictions.
    pub flags: L,
    /// `newcomer_window_s` (0 unless `restrict_newcomers`).
    pub newcomer_window_s: u64,
    /// The forced minimum slowmode, s.
    pub forced_slowmode_s: u32,
    /// The enabling moderator.
    pub actor: MemberId,
    /// Its top position at enable time; `None` for the owner (+∞).
    pub actor_top: Option<u32>,
    /// The moderator's reason.
    pub reason: Option<String>,
    /// Enable time, ms.
    pub created_at: u64,
    /// Expiry, ms.
    pub expires_at: u64,
}

const COLUMNS: &str = "lockdown_id, permission_mask, pause_joins, disable_redemption, \
    force_approval, restrict_newcomers_s, disable_links, min_slowmode_s, restrict_expensive, \
    actor_member_id, actor_top_position, reason, created_at, expires_at";

fn decode(row: &Row<'_>) -> rusqlite::Result<LockdownRow> {
    let mask = Permissions::from_i64(row.get(1)?);
    let window = sql::uint(row, 5)?;
    let flags = [
        (row.get::<_, bool>(2)?, L::PAUSE_JOINS),
        (row.get::<_, bool>(3)?, L::DISABLE_INVITE_REDEEM),
        (row.get::<_, bool>(4)?, L::REQUIRE_APPROVAL),
        (window > 0, L::RESTRICT_NEWCOMERS),
        (row.get::<_, bool>(6)?, L::DISABLE_LINKS),
        (row.get::<_, bool>(8)?, L::RESTRICT_EXPENSIVE),
        (
            mask.contains(Permissions::CREATE_INVITE),
            L::DISABLE_INVITE_CREATE,
        ),
        (
            mask.contains(Permissions::ATTACH_FILES),
            L::DISABLE_ATTACHMENTS,
        ),
        (
            mask.contains(Permissions::MENTION_EVERYONE),
            L::DISABLE_MASS_MENTIONS,
        ),
        (mask.contains(Permissions::CONNECT), L::RESTRICT_VOICE),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .fold(L::empty(), |acc, (_, f)| acc | f);
    let top: Option<i64> = row.get(10)?;
    Ok(LockdownRow {
        id: sql::id(row, 0)?,
        flags,
        newcomer_window_s: window,
        forced_slowmode_s: row.get(7)?,
        actor: sql::id(row, 9)?,
        actor_top: top.map(|t| u32::try_from(t).unwrap_or(u32::MAX)),
        reason: row.get(11)?,
        created_at: sql::uint(row, 12)?,
        expires_at: sql::uint(row, 13)?,
    })
}

/// The open (not ended) lockdown of `c`, whether or not it has expired yet.
///
/// # Errors
/// SQLite errors.
pub(crate) fn open(conn: &Connection, c: CommunityId) -> rusqlite::Result<Option<LockdownRow>> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM lockdowns WHERE community_id = ?1 AND ended_at IS NULL"),
        [c.as_bytes()],
        decode,
    )
    .optional()
}

/// Inserts `row` as the open lockdown of `c`.
///
/// # Errors
/// SQLite errors (also when another row is still open).
pub(crate) fn insert(conn: &Connection, c: CommunityId, row: &LockdownRow) -> rusqlite::Result<()> {
    let window = if row.flags.contains(L::RESTRICT_NEWCOMERS) {
        row.newcomer_window_s
    } else {
        0
    };
    conn.execute(
        &format!(
            "INSERT INTO lockdowns (community_id, {COLUMNS}) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)"
        ),
        params![
            c.as_bytes(),
            row.id.as_bytes(),
            row.flags.permission_mask().to_i64(),
            row.flags.contains(L::PAUSE_JOINS),
            row.flags.contains(L::DISABLE_INVITE_REDEEM),
            row.flags.contains(L::REQUIRE_APPROVAL),
            sql::int(window)?,
            row.flags.contains(L::DISABLE_LINKS),
            row.forced_slowmode_s,
            row.flags.contains(L::RESTRICT_EXPENSIVE),
            row.actor.as_bytes(),
            row.actor_top,
            row.reason,
            sql::int(row.created_at)?,
            sql::int(row.expires_at)?,
        ],
    )?;
    Ok(())
}
