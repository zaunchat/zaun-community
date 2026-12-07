//! Relay-only attachments a bundle brought (ADR-0013): each one's sender description is
//! checked against this host's file servers and limit, as `attachment.upload` checks it. One
//! this host would not take, or past its end, expires now, its keys forgotten, so this host
//! never contacts a file server its operator did not choose.

use rusqlite::{Connection, params};
use zaun_community_protocol::ids::{AttachmentId, CommunityId};

use crate::RelayQuery;
use crate::repo::attachments;
use crate::service::HostInfo;

/// Checks community `c`'s relay-only attachments; returns how many expired.
///
/// # Errors
/// SQLite errors (also a description that does not open under this host's key).
pub(super) fn recheck(
    tx: &Connection,
    host: &HostInfo,
    c: CommunityId,
    now: u64,
) -> rusqlite::Result<u64> {
    let rows: Vec<(AttachmentId, i64, i64)> = {
        let mut stmt = tx.prepare(
            "SELECT attachment_id, size, expires_at FROM attachments \
             WHERE community_id = ?1 AND state = 'relay'",
        )?;
        let mapped = stmt.query_map(params![c.as_bytes()], |r| {
            let id: Vec<u8> = r.get(0)?;
            Ok((
                AttachmentId::from_slice(&id).unwrap_or(AttachmentId::from_bytes([0; 16])),
                r.get(1)?,
                r.get(2)?,
            ))
        })?;
        mapped.collect::<rusqlite::Result<_>>()?
    };
    let mut expired = 0;
    for (a, size, expires_at) in rows {
        let size = u64::try_from(size).unwrap_or(u64::MAX);
        let ends = u64::try_from(expires_at).unwrap_or(0);
        let taken = ends > now
            && match (host.attachments, host.relay_check) {
                (Some(limits), Some(check)) => attachments::sender(tx, c, a)?.is_some_and(|d| {
                    check(&RelayQuery {
                        description: &d,
                        size,
                        max_bytes: limits.max_bytes,
                        file_servers: &host.file_servers,
                    })
                    .is_ok()
                }),
                _ => false,
            };
        if !taken && attachments::expire(tx, c, a, now.min(ends))? {
            expired += 1;
        }
    }
    Ok(expired)
}
