//! The approval queue (`membership_requests`): the request row, its note, the pending list.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::ids::{CommunityId, InviteId, MemberId};

use crate::service::membership::transitions::id16;

/// A request row: `(via_invite, note, expires_at)`.
pub(crate) type RequestRow = (Option<InviteId>, Option<String>, u64);

/// The request row of `m`.
pub(crate) fn request_of(
    tx: &Connection,
    c: CommunityId,
    m: MemberId,
) -> rusqlite::Result<Option<RequestRow>> {
    tx.query_row(
        "SELECT via_invite, answers, expires_at FROM membership_requests \
         WHERE community_id = ?1 AND member_id = ?2",
        params![c.as_bytes(), m.as_bytes()],
        |row| {
            let via: Option<Vec<u8>> = row.get(0)?;
            let via = via
                .and_then(|b| <[u8; 16]>::try_from(b).ok())
                .map(InviteId::from_bytes);
            let at: i64 = row.get(2)?;
            Ok((via, row.get(1)?, u64::try_from(at).unwrap_or(0)))
        },
    )
    .optional()
}

/// Stores the request note (`membership_requests.answers`).
// SPEC: schema.md has no `note` column; the `answers` column (≤ 2 000 characters) holds the
// note (≤ 500 scalars).
pub(crate) fn set_note(
    tx: &Connection,
    c: CommunityId,
    m: MemberId,
    note: &str,
) -> rusqlite::Result<()> {
    tx.execute(
        "UPDATE membership_requests SET answers = ?3 WHERE community_id = ?1 AND member_id = ?2",
        params![c.as_bytes(), m.as_bytes(), note],
    )?;
    Ok(())
}

/// Up to `limit` pending members after `after`, by id.
pub(crate) fn pending_ids(
    tx: &Connection,
    c: CommunityId,
    after: Option<MemberId>,
    limit: u32,
) -> rusqlite::Result<Vec<MemberId>> {
    let mut stmt = tx.prepare(
        "SELECT member_id FROM members WHERE community_id = ?1 AND state = 'pending' \
         AND (?2 IS NULL OR member_id > ?2) ORDER BY member_id LIMIT ?3",
    )?;
    let after = after.map(|a| a.as_bytes().to_vec());
    let rows = stmt.query_map(params![c.as_bytes(), after, limit], |row| id16(row, 0))?;
    rows.map(|r| r.map(MemberId::from_bytes)).collect()
}
