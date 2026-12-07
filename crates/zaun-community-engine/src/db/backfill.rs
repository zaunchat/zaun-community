//! Data fixes that a migration's SQL cannot do alone, run in the same transaction right after
//! that migration's SQL.

use rusqlite::{Connection, params};
use zaun_community_protocol::signed::{HostDelegation, SignedObject};

use crate::repo::communities::expires_column;

/// A backfill and the migration version it follows.
pub(super) type Backfill = (u32, fn(&Connection) -> rusqlite::Result<()>);

/// Every backfill, by the version of the migration it completes.
pub(super) const BACKFILLS: &[Backfill] =
    &[(17, delegation_expiry), (23, crate::repo::search::backfill)];

/// Migration 17: `communities.delegation_expires_at` from each row's stored delegation.
///
/// The stored delegation was verified when it was accepted (ADR-0006). One that no longer
/// decodes is a corrupt row; it is treated as expired (0), so the host stops operating that
/// community instead of operating it without a known expiry.
fn delegation_expiry(conn: &Connection) -> rusqlite::Result<()> {
    let mut rows = conn.prepare("SELECT community_id, delegation FROM communities")?;
    let rows = rows
        .query_map([], |r| {
            Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut update =
        conn.prepare("UPDATE communities SET delegation_expires_at = ?2 WHERE community_id = ?1")?;
    for (community, delegation) in rows {
        let expires = match HostDelegation::decode_unverified(&delegation) {
            Ok(g) => expires_column(g.expires_at),
            Err(_) => Some(0),
        };
        update.execute(params![community, expires])?;
    }
    Ok(())
}
