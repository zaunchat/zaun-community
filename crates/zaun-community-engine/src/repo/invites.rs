//! The `invites` and `invite_roles` tables (specification §8.6). Only the secret's hash is
//! stored; lookups by hash are the one unscoped query (`schema.md`, tenant isolation).

use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::ids::{ChannelId, CommunityId, InviteId, MemberId, RoleId};

pub use crate::repo::invite_ops::{add_use, list, revoke, roles};
use crate::repo::sql;

/// An `invites` row, without its community.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteRecord {
    /// Public handle.
    pub invite_id: InviteId,
    /// `SHA3-256("zaun/invite/v1" ‖ 0x00 ‖ secret)`.
    pub secret_hash: [u8; 32],
    /// The issuer.
    pub created_by: MemberId,
    /// Landing channel.
    pub channel_id: Option<ChannelId>,
    /// `None` = unlimited.
    pub max_uses: Option<u32>,
    /// Redemptions so far.
    pub uses: u32,
    /// Expiry; `None` = never.
    pub expires_at: Option<u64>,
    /// Revocation time.
    pub revoked_at: Option<u64>,
    /// Joins start `pending`.
    pub requires_approval: bool,
    /// Skips the approval queue.
    pub pre_approved: bool,
    /// The issuer is recorded as sponsor.
    pub sponsored: bool,
    /// Stricter-only admission overrides, JSON text.
    pub admission_overrides: String,
    /// Creation time.
    pub created_at: u64,
}

impl InviteRecord {
    /// Whether it can be redeemed at `now`: not revoked, not expired, not exhausted.
    #[must_use]
    pub fn usable(&self, now: u64) -> bool {
        self.revoked_at.is_none()
            && self.expires_at.is_none_or(|e| now < e)
            && self.max_uses.is_none_or(|m| self.uses < m)
    }
}

pub(super) const COLUMNS: &str = "invite_id, secret_hash, created_by, channel_id, max_uses, uses, expires_at, \
    revoked_at, requires_approval, pre_approved, sponsored, admission_overrides, created_at";

/// Inserts `rec` and its default roles.
///
/// # Errors
/// SQLite errors.
pub fn insert(
    conn: &Connection,
    c: CommunityId,
    rec: &InviteRecord,
    roles: &[RoleId],
) -> rusqlite::Result<()> {
    conn.prepare_cached(&format!(
        "INSERT INTO invites (community_id, {COLUMNS}) VALUES \
             (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)"
    ))?
    .execute(params![
        c.as_bytes(),
        rec.invite_id.as_bytes(),
        rec.secret_hash,
        rec.created_by.as_bytes(),
        rec.channel_id.as_ref().map(ChannelId::as_bytes),
        rec.max_uses,
        rec.uses,
        sql::opt_int(rec.expires_at)?,
        sql::opt_int(rec.revoked_at)?,
        rec.requires_approval,
        rec.pre_approved,
        rec.sponsored,
        rec.admission_overrides,
        sql::int(rec.created_at)?,
    ])?;
    for role in roles {
        conn.prepare_cached(
            "INSERT INTO invite_roles (community_id, invite_id, role_id) VALUES (?1, ?2, ?3)",
        )?
        .execute(params![
            c.as_bytes(),
            rec.invite_id.as_bytes(),
            role.as_bytes()
        ])?;
    }
    Ok(())
}

/// The invitation of `c` whose secret hashes to `hash`.
///
/// # Errors
/// SQLite errors.
pub fn by_secret(
    conn: &Connection,
    c: CommunityId,
    hash: &[u8; 32],
) -> rusqlite::Result<Option<InviteRecord>> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM invites WHERE community_id = ?1 AND secret_hash = ?2"
    ))?
    .query_row(params![c.as_bytes(), hash], decode)
    .optional()
}

/// Invitation `id` of `c`.
///
/// # Errors
/// SQLite errors.
pub fn get(
    conn: &Connection,
    c: CommunityId,
    id: InviteId,
) -> rusqlite::Result<Option<InviteRecord>> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM invites WHERE community_id = ?1 AND invite_id = ?2"
    ))?
    .query_row(params![c.as_bytes(), id.as_bytes()], decode)
    .optional()
}

pub(super) fn decode(row: &Row<'_>) -> rusqlite::Result<InviteRecord> {
    Ok(InviteRecord {
        invite_id: sql::id(row, 0)?,
        secret_hash: sql::array(row, 1)?,
        created_by: sql::id(row, 2)?,
        channel_id: sql::opt_id(row, 3)?,
        max_uses: row.get(4)?,
        uses: row.get(5)?,
        expires_at: sql::opt_uint(row, 6)?,
        revoked_at: sql::opt_uint(row, 7)?,
        requires_approval: row.get(8)?,
        pre_approved: row.get(9)?,
        sponsored: row.get(10)?,
        admission_overrides: row.get(11)?,
        created_at: sql::uint(row, 12)?,
    })
}
