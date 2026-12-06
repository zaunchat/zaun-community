//! The members admitted through an invitation, for `invite.uses` (specification §8.6).

use rusqlite::types::Type;
use rusqlite::{Connection, params};
use zaun_community_protocol::ids::{CommunityId, InviteId, MemberId};
use zaun_community_protocol::model::MembershipState;

/// One member admitted through the invitation: `(member, joined_at, state)`.
pub type UseRow = (MemberId, u64, MembershipState);

fn bad(idx: usize, ty: Type) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(idx, ty, "undecodable member column".into())
}

/// The `members.state` text as a [`MembershipState`].
fn state(text: &str) -> Option<MembershipState> {
    Some(match text {
        "pending" => MembershipState::Pending,
        "probation" => MembershipState::Probation,
        "active" => MembershipState::Active,
        "suspended" => MembershipState::Suspended,
        "banned" => MembershipState::Banned,
        "left" => MembershipState::Left,
        _ => return None,
    })
}

/// Up to `limit` members of `c` admitted through invitation `invite`, by member id after
/// `after`. A member still `pending` has no `joined_at`; its request time is used.
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn page(
    conn: &Connection,
    c: CommunityId,
    invite: InviteId,
    after: Option<MemberId>,
    limit: u32,
) -> rusqlite::Result<Vec<UseRow>> {
    let mut stmt = conn.prepare(
        "SELECT member_id, coalesce(joined_at, requested_at), state FROM members \
         WHERE community_id = ?1 AND invited_by_invite = ?2 AND member_id > ?3 \
         ORDER BY member_id LIMIT ?4",
    )?;
    let after = after.map_or([0u8; 16], |a| *a.as_bytes());
    stmt.query_map(
        params![c.as_bytes(), invite.as_bytes(), after, limit],
        |row| {
            let id: Vec<u8> = row.get(0)?;
            let at: i64 = row.get(1)?;
            let text: String = row.get(2)?;
            Ok((
                MemberId::from_slice(&id).ok_or_else(|| bad(0, Type::Blob))?,
                u64::try_from(at).map_err(|_| bad(1, Type::Integer))?,
                state(&text).ok_or_else(|| bad(2, Type::Text))?,
            ))
        },
    )?
    .collect()
}
