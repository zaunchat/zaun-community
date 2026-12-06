//! The `communities` rows, their descriptor history and delegations.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::ids::{CommunityId, MemberId};
use zaun_community_protocol::signed::delegation_expired;

use crate::repo::sql;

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
    /// The delegation's `expires_at` (§4.2 field 9), copied from the verified delegation
    /// whenever it changes; `None` when it never expires.
    pub delegation_expires_at: Option<u64>,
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

impl CommunityRecord {
    /// Whether this host operates the community at `now`: it is active and the delegation it
    /// holds has not expired (§4.2, §4.3 rule 4, with the same clock-skew allowance).
    #[must_use]
    pub const fn operating(&self, now: u64) -> bool {
        StateOwner {
            state: self.state,
            owner: self.owner_member_id,
            delegation_expires_at: self.delegation_expires_at,
        }
        .operating(now)
    }
}

/// `delegation_expires_at` as stored: a time past `i64::MAX` ms (never reached) is stored as
/// `i64::MAX`.
#[must_use]
pub fn expires_column(expires_at: Option<u64>) -> Option<i64> {
    expires_at.map(|e| i64::try_from(e).unwrap_or(i64::MAX))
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
    conn.prepare_cached(
        "INSERT INTO communities (community_id, descriptor, descriptor_sig, revision, \
         delegation, delegation_sig, delegation_epoch, owner_member_id, state, settings, \
         created_at, delegation_expires_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )?
    .execute(params![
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
        expires_column(rec.delegation_expires_at),
    ])?;
    Ok(())
}

/// The owner bound by the descriptor of `community` (`owner_member_id`), without reading the
/// signed blobs; `None` when there is no such community or no owner.
///
/// # Errors
/// SQLite errors, or a stored id of the wrong length.
pub fn owner(conn: &Connection, community: CommunityId) -> rusqlite::Result<Option<MemberId>> {
    Ok(conn
        .prepare_cached("SELECT owner_member_id FROM communities WHERE community_id = ?1")?
        .query_row([community.as_bytes()], |row| sql::opt_id(row, 0))
        .optional()?
        .flatten())
}

/// What every command needs of its community, without the signed blobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateOwner {
    /// Lifecycle state.
    pub state: CommunityState,
    /// The owner's member row (`owner_member_id`).
    pub owner: Option<MemberId>,
    /// The delegation's `expires_at`.
    pub delegation_expires_at: Option<u64>,
}

impl StateOwner {
    /// [`CommunityRecord::operating`], from the slim row.
    #[must_use]
    pub const fn operating(&self, now: u64) -> bool {
        matches!(self.state, CommunityState::Active)
            && !delegation_expired(self.delegation_expires_at, now)
    }
}

/// The state, owner and delegation expiry of `community` (one cached statement that reads
/// none of the descriptor and delegation bytes), for the per-command checks.
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn state_owner(
    conn: &Connection,
    community: CommunityId,
) -> rusqlite::Result<Option<StateOwner>> {
    conn.prepare_cached(
        "SELECT state, owner_member_id, delegation_expires_at FROM communities \
         WHERE community_id = ?1",
    )?
    .query_row([community.as_bytes()], |row| {
        Ok(StateOwner {
            state: sql::text(row, 0, CommunityState::parse)?,
            owner: sql::opt_id(row, 1)?,
            delegation_expires_at: sql::opt_uint(row, 2)?,
        })
    })
    .optional()
}

/// The community `community`, if this host holds it.
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn get(conn: &Connection, community: CommunityId) -> rusqlite::Result<Option<CommunityRecord>> {
    conn.prepare_cached(
        "SELECT descriptor, descriptor_sig, revision, delegation, delegation_sig, \
         delegation_epoch, owner_member_id, state, settings, created_at, \
         delegation_expires_at FROM communities WHERE community_id = ?1",
    )?
    .query_row([community.as_bytes()], |row| {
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
            delegation_expires_at: sql::opt_uint(row, 10)?,
        })
    })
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
    conn.prepare_cached(
        "INSERT INTO community_descriptor_history (community_id, revision, descriptor, \
         descriptor_sig, received_at) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?
    .execute(params![
        community.as_bytes(),
        sql::int(rec.revision)?,
        rec.descriptor,
        rec.descriptor_sig,
        sql::int(now)?,
    ])?;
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
    conn.prepare_cached(
        "INSERT OR IGNORE INTO community_delegation_history (community_id, epoch, delegation, \
         delegation_sig, received_at) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?
    .execute(params![
        community.as_bytes(),
        sql::int(rec.delegation_epoch)?,
        rec.delegation,
        rec.delegation_sig,
        sql::int(now)?,
    ])?;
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
    let mut stmt = conn.prepare_cached(
        "SELECT epoch, delegation, delegation_sig FROM community_delegation_history \
         WHERE community_id = ?1 ORDER BY epoch",
    )?;
    let rows = stmt.query_map([community.as_bytes()], |r| {
        Ok((sql::uint(r, 0)?, r.get(1)?, r.get(2)?))
    })?;
    rows.collect()
}
