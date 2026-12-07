//! The trash of attachments whose row is gone: bytes to remove, and relay uploads to take off
//! the file servers with their sealed description.

use super::relay::{LABEL, text};
use crate::db::secrets::UNSEAL;
use crate::repo::sql;
use crate::transport::RelayFile;
use rusqlite::{Connection, params};
use zaun_community_protocol::ids::{AttachmentId, CommunityId};

/// One attachment whose row is gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trashed {
    /// The community.
    pub community: CommunityId,
    /// The attachment.
    pub attachment: AttachmentId,
    /// A relay-only attachment's upload, its description opened: it goes off the servers.
    pub relay: Option<RelayFile>,
}

/// Takes up to `limit` attachments whose row is gone. A sealed description that no longer
/// opens (another host's key) is dropped: its upload then expires on the servers.
///
/// # Errors
/// SQLite errors.
pub fn take_trash(conn: &Connection, limit: usize) -> rusqlite::Result<Vec<Trashed>> {
    type Row = (
        CommunityId,
        AttachmentId,
        Option<Vec<u8>>,
        Option<u64>,
        Option<u64>,
    );
    let taken: Vec<Row> = {
        let mut stmt = conn.prepare_cached(
            "SELECT community_id, attachment_id, relay_sender_sealed, relay_size, \
             relay_expires_at FROM attachment_trash LIMIT ?1",
        )?;
        let rows = stmt.query_map([i64::try_from(limit).unwrap_or(i64::MAX)], |r| {
            Ok((
                sql::id(r, 0)?,
                sql::id(r, 1)?,
                r.get(2)?,
                sql::opt_uint(r, 3)?,
                sql::opt_uint(r, 4)?,
            ))
        })?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut out = Vec::with_capacity(taken.len());
    for (c, a, sealed, size, expires_at) in taken {
        let relay = match (sealed, size, expires_at) {
            (Some(sealed), Some(size), Some(expires_at)) => {
                open(conn, c, a, &sealed).ok().map(|plain| RelayFile {
                    sender: text(plain),
                    size,
                    expires_at,
                })
            }
            _ => None,
        };
        conn.prepare_cached(
            "DELETE FROM attachment_trash WHERE community_id = ?1 AND attachment_id = ?2",
        )?
        .execute(params![c.as_bytes(), a.as_bytes()])?;
        out.push(Trashed {
            community: c,
            attachment: a,
            relay,
        });
    }
    Ok(out)
}

fn open(
    conn: &Connection,
    c: CommunityId,
    a: AttachmentId,
    sealed: &[u8],
) -> rusqlite::Result<Vec<u8>> {
    conn.prepare_cached(&format!("SELECT {UNSEAL}('{LABEL}', ?1, ?2, '', ?3)"))?
        .query_row(params![c.as_bytes(), a.as_bytes(), sealed], |r| r.get(0))
}
