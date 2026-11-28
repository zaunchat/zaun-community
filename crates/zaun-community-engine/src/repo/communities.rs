//! The `communities` table: one row per hosted community.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::ids::{CommunityId, MemberId};

use super::sql;

/// `communities.state`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CommunityState {
    /// Serving traffic.
    Active,
    /// Suspended by the operator.
    Suspended,
    /// Deleted: all traffic stops; the row is purged later (`schema.md`, "Deleting a community").
    Deleted,
}

impl CommunityState {
    /// The stored text.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Suspended => "suspended",
            Self::Deleted => "deleted",
        }
    }

    /// Parses the stored text.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        [Self::Active, Self::Suspended, Self::Deleted]
            .into_iter()
            .find(|s| s.as_str() == text)
    }
}

/// A `communities` row, without its key (passed separately; see [`crate::repo`]).
///
/// The descriptor and delegation are the exact canonical bytes that were verified
/// (ADR-0006), never re-encoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommunityRecord {
    /// Canonical `CommunityDescriptor` bytes.
    pub descriptor: Vec<u8>,
    /// Its hybrid signature.
    pub descriptor_sig: Vec<u8>,
    /// Descriptor revision.
    pub revision: u64,
    /// Canonical `HostDelegation` bytes naming this host.
    pub delegation: Vec<u8>,
    /// Its signature.
    pub delegation_sig: Vec<u8>,
    /// Delegation epoch.
    pub delegation_epoch: u64,
    /// The owner's member row in this community. The foreign key is deferred, so the owner
    /// may be inserted later in the same transaction.
    pub owner_member_id: Option<MemberId>,
    /// Lifecycle state.
    pub state: CommunityState,
    /// Host-side settings, a JSON object as text (`MANAGE_COMMUNITY`).
    pub settings: String,
    /// Creation time, ms since the Unix epoch.
    pub created_at: u64,
}

/// Inserts the community `community`.
///
/// # Errors
/// SQLite errors, including a duplicate id or a failed `CHECK`.
pub fn insert(
    conn: &Connection,
    community: CommunityId,
    rec: &CommunityRecord,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO communities (community_id, descriptor, descriptor_sig, revision, \
         delegation, delegation_sig, delegation_epoch, owner_member_id, state, settings, \
         created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            community.as_bytes(),
            rec.descriptor,
            rec.descriptor_sig,
            sql::int(rec.revision)?,
            rec.delegation,
            rec.delegation_sig,
            sql::int(rec.delegation_epoch)?,
            rec.owner_member_id.as_ref().map(MemberId::as_bytes),
            rec.state.as_str(),
            rec.settings,
            sql::int(rec.created_at)?,
        ],
    )?;
    Ok(())
}

/// The owner bound by the descriptor of `community` (`owner_member_id`), without reading the
/// signed blobs; `None` when there is no such community or no owner.
///
/// # Errors
/// SQLite errors, or a stored id of the wrong length.
pub fn owner(conn: &Connection, community: CommunityId) -> rusqlite::Result<Option<MemberId>> {
    Ok(conn
        .query_row(
            "SELECT owner_member_id FROM communities WHERE community_id = ?1",
            [community.as_bytes()],
            |row| sql::opt_id(row, 0),
        )
        .optional()?
        .flatten())
}

/// The community `community`, if this host holds it.
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn get(conn: &Connection, community: CommunityId) -> rusqlite::Result<Option<CommunityRecord>> {
    conn.query_row(
        "SELECT descriptor, descriptor_sig, revision, delegation, delegation_sig, \
         delegation_epoch, owner_member_id, state, settings, created_at \
         FROM communities WHERE community_id = ?1",
        [community.as_bytes()],
        |row| {
            Ok(CommunityRecord {
                descriptor: row.get(0)?,
                descriptor_sig: row.get(1)?,
                revision: sql::uint(row, 2)?,
                delegation: row.get(3)?,
                delegation_sig: row.get(4)?,
                delegation_epoch: sql::uint(row, 5)?,
                owner_member_id: sql::opt_id(row, 6)?,
                state: sql::text(row, 7, CommunityState::parse)?,
                settings: row.get(8)?,
                created_at: sql::uint(row, 9)?,
            })
        },
    )
    .optional()
}

/// Records an accepted descriptor revision in `community_descriptor_history`, and its
/// delegation in `community_delegation_history` when that epoch is new.
///
/// # Errors
/// SQLite errors.
pub fn insert_history(
    conn: &Connection,
    community: CommunityId,
    rec: &CommunityRecord,
    now: u64,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO community_descriptor_history (community_id, revision, descriptor, \
         descriptor_sig, received_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            community.as_bytes(),
            sql::int(rec.revision)?,
            rec.descriptor,
            rec.descriptor_sig,
            sql::int(now)?,
        ],
    )?;
    insert_delegation(conn, community, rec, now)
}

/// Records `rec`'s delegation in `community_delegation_history` unless its epoch is there.
///
/// # Errors
/// SQLite errors.
pub fn insert_delegation(
    conn: &Connection,
    community: CommunityId,
    rec: &CommunityRecord,
    now: u64,
) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO community_delegation_history (community_id, epoch, delegation, \
         delegation_sig, received_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            community.as_bytes(),
            sql::int(rec.delegation_epoch)?,
            rec.delegation,
            rec.delegation_sig,
            sql::int(now)?,
        ],
    )?;
    Ok(())
}

/// A stored delegation: its epoch, canonical bytes and signature.
pub type StoredDelegation = (u64, Vec<u8>, Vec<u8>);

/// Every delegation `community` was operated under, by epoch.
///
/// # Errors
/// SQLite errors.
pub fn delegations(
    conn: &Connection,
    community: CommunityId,
) -> rusqlite::Result<Vec<StoredDelegation>> {
    let mut stmt = conn.prepare(
        "SELECT epoch, delegation, delegation_sig FROM community_delegation_history \
         WHERE community_id = ?1 ORDER BY epoch",
    )?;
    let rows = stmt.query_map([community.as_bytes()], |r| {
        Ok((sql::uint(r, 0)?, r.get(1)?, r.get(2)?))
    })?;
    rows.collect()
}
