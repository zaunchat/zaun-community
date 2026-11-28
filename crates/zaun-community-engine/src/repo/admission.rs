//! The `admission_policy` table (ADR-0016, specification §8.9): one row per community.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::InviteCreation;
use zaun_community_protocol::ids::{CommunityId, MemberId};

use super::sql;

/// The hot fields of a community's admission policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PolicyRecord {
    /// `none`, `low`, `medium`, `high`, `highest` or `custom`.
    pub preset: String,
    /// Joins start `pending`.
    pub requires_approval: bool,
    /// Seconds after admission before posting (§6.4).
    pub waiting_period_s: u64,
    /// Seconds in probation (0 = none).
    pub probation_period_s: u64,
    /// Bits removed during probation.
    pub newcomer_restrictions: Permissions,
    /// Who may create invitations.
    pub invite_creation: InviteCreation,
    /// Community admission cap per hour.
    pub joins_per_hour: u32,
    /// Pending cap.
    pub pending_cap: u32,
    /// Pending expiry, seconds.
    pub pending_ttl_s: u64,
}

const fn creation_text(c: InviteCreation) -> &'static str {
    match c {
        InviteCreation::Permission => "permission",
        InviteCreation::Active => "active",
        InviteCreation::Moderators => "moderators",
    }
}

fn parse_creation(text: &str) -> Option<InviteCreation> {
    match text {
        "permission" => Some(InviteCreation::Permission),
        "active" => Some(InviteCreation::Active),
        "moderators" => Some(InviteCreation::Moderators),
        _ => None,
    }
}

/// Inserts the policy of `c`, written by `by`.
///
/// # Errors
/// SQLite errors.
pub fn insert(
    conn: &Connection,
    c: CommunityId,
    p: &PolicyRecord,
    by: MemberId,
    now: u64,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO admission_policy (community_id, rev, preset, requires_approval, \
         waiting_period_s, probation_period_s, newcomer_restrictions, invite_creation, \
         joins_per_hour, pending_cap, pending_ttl_s, updated_at, updated_by) \
         VALUES (?1, 1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            c.as_bytes(),
            p.preset,
            p.requires_approval,
            sql::int(p.waiting_period_s)?,
            sql::int(p.probation_period_s)?,
            p.newcomer_restrictions.to_i64(),
            creation_text(p.invite_creation),
            p.joins_per_hour,
            p.pending_cap,
            sql::int(p.pending_ttl_s)?,
            sql::int(now)?,
            by.as_bytes(),
        ],
    )?;
    Ok(())
}

/// The policy of `c`.
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn get(conn: &Connection, c: CommunityId) -> rusqlite::Result<Option<PolicyRecord>> {
    conn.query_row(
        "SELECT preset, requires_approval, waiting_period_s, probation_period_s, \
         newcomer_restrictions, invite_creation, joins_per_hour, pending_cap, pending_ttl_s \
         FROM admission_policy WHERE community_id = ?1",
        [c.as_bytes()],
        |row| {
            Ok(PolicyRecord {
                preset: row.get(0)?,
                requires_approval: row.get(1)?,
                waiting_period_s: sql::uint(row, 2)?,
                probation_period_s: sql::uint(row, 3)?,
                newcomer_restrictions: Permissions::from_i64(row.get(4)?),
                invite_creation: sql::text(row, 5, parse_creation)?,
                joins_per_hour: row.get(6)?,
                pending_cap: row.get(7)?,
                pending_ttl_s: sql::uint(row, 8)?,
            })
        },
    )
    .optional()
}
