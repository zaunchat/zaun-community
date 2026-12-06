//! The read floors (`member_channel_floor`, ADR-0014) of many members in one channel at once:
//! the distributor's read for every recipient of a channel event. Single rows and writes are
//! in [`crate::repo::delivery`].

use rusqlite::{Connection, params_from_iter};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};

use crate::repo::{batch, sql};

/// The stored `floor_seq` in `ch` of each of `members` that has one, in no particular order;
/// a member without a row is left out (read as the head, as
/// [`delivery::floor`](crate::repo::delivery::floor) says). One statement per 64 members.
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn of_members(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
    members: &[MemberId],
) -> rusqlite::Result<Vec<(MemberId, u64)>> {
    let sql = format!(
        "SELECT member_id, floor_seq FROM member_channel_floor \
         WHERE community_id = ?1 AND channel_id = ?2 AND member_id IN ({})",
        batch::placeholders(3)
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut out = Vec::new();
    for chunk in batch::chunks(members) {
        let head = [c.as_bytes().as_slice(), ch.as_bytes().as_slice()];
        let args = head.into_iter().chain(chunk);
        for row in stmt.query_map(params_from_iter(args), |r| {
            Ok((sql::id(r, 0)?, sql::uint(r, 1)?))
        })? {
            out.push(row?);
        }
    }
    Ok(out)
}
