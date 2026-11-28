//! The `audit_log` table (specification §8.8) and the active lockdown read
//! (specification §8.10), both small per-community records.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::ids::{AuditId, ChannelId, CommunityId, MemberId};
use zaun_community_protocol::permissions::{Lockdown, LockdownRestrictions};

use super::sql;

/// One audit entry to insert.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditRecord {
    /// The entry id.
    pub audit_id: AuditId,
    /// Who acted; `None` when the host itself did (a timer, specification §8.8).
    pub actor: Option<MemberId>,
    /// The §8.8 action name.
    pub action: &'static str,
    /// The `target_kind` column (`channel`, `message`, `invite`, …).
    pub target_kind: &'static str,
    /// The target id bytes.
    pub target_id: Option<Vec<u8>>,
    /// The channel concerned, so listings can hide entries about hidden channels.
    pub channel_id: Option<ChannelId>,
    /// Moderator-supplied reason.
    pub reason: Option<String>,
    /// `{"field": [old, new]}` JSON text; never message content or secrets.
    pub changes: String,
}

/// Inserts `rec`.
///
/// # Errors
/// SQLite errors.
pub fn insert(
    conn: &Connection,
    c: CommunityId,
    rec: &AuditRecord,
    now: u64,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO audit_log (audit_id, community_id, actor_member_id, action, target_kind, \
         target_id, channel_id, reason, changes, created_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            rec.audit_id.as_bytes(),
            c.as_bytes(),
            rec.actor.as_ref().map(MemberId::as_bytes),
            rec.action,
            rec.target_kind,
            rec.target_id,
            rec.channel_id.as_ref().map(ChannelId::as_bytes),
            rec.reason,
            rec.changes,
            sql::int(now)?,
        ],
    )?;
    Ok(())
}

/// The active lockdown of `c` at `now` as the resolver and admission see it, plus its forced
/// minimum slowmode in seconds.
///
/// # Errors
/// SQLite errors.
pub fn active_lockdown(
    conn: &Connection,
    c: CommunityId,
    now: u64,
) -> rusqlite::Result<Option<(Lockdown, u32)>> {
    conn.query_row(
        "SELECT permission_mask, pause_joins, disable_redemption, force_approval, \
         restrict_newcomers_s, disable_links, min_slowmode_s, expires_at, restrict_expensive \
         FROM lockdowns \
         WHERE community_id = ?1 AND ended_at IS NULL AND expires_at > ?2",
        params![c.as_bytes(), sql::int(now)?],
        |row| {
            let mask = Permissions::from_i64(row.get(0)?);
            let mut r = LockdownRestrictions::empty();
            let flags = [
                (row.get::<_, bool>(1)?, LockdownRestrictions::PAUSE_JOINS),
                (
                    row.get::<_, bool>(2)?,
                    LockdownRestrictions::DISABLE_INVITE_REDEEM,
                ),
                (
                    row.get::<_, bool>(3)?,
                    LockdownRestrictions::REQUIRE_APPROVAL,
                ),
                (
                    row.get::<_, i64>(4)? > 0,
                    LockdownRestrictions::RESTRICT_NEWCOMERS,
                ),
                (row.get::<_, bool>(5)?, LockdownRestrictions::DISABLE_LINKS),
                (
                    row.get::<_, bool>(8)?,
                    LockdownRestrictions::RESTRICT_EXPENSIVE,
                ),
                (
                    mask.contains(Permissions::CREATE_INVITE),
                    LockdownRestrictions::DISABLE_INVITE_CREATE,
                ),
                (
                    mask.contains(Permissions::ATTACH_FILES),
                    LockdownRestrictions::DISABLE_ATTACHMENTS,
                ),
                (
                    mask.contains(Permissions::MENTION_EVERYONE),
                    LockdownRestrictions::DISABLE_MASS_MENTIONS,
                ),
                (
                    mask.contains(Permissions::CONNECT),
                    LockdownRestrictions::RESTRICT_VOICE,
                ),
            ];
            for (on, flag) in flags {
                if on {
                    r |= flag;
                }
            }
            let lockdown = Lockdown {
                restrictions: r,
                expires_at_ms: sql::uint(row, 7)?,
                newcomer_window_ms: sql::uint(row, 4)?.saturating_mul(1000),
            };
            Ok((lockdown, row.get(6)?))
        },
    )
    .optional()
}
