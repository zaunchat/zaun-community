//! The `member_roles` table. `@everyone` is implicit and never stored (the schema refuses it).

use rusqlite::{Connection, params, params_from_iter};
use zaun_community_protocol::ids::{CommunityId, MemberId, RoleId};

use crate::repo::{batch, sql};

/// Assigns `role` to `member`, both in `community`. Assigning a held role again is a no-op.
///
/// # Errors
/// SQLite errors: the member or role is not in `community` (composite foreign keys), or the
/// role is `@everyone`.
pub fn add(
    conn: &Connection,
    community: CommunityId,
    member: MemberId,
    role: RoleId,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT INTO member_roles (community_id, member_id, role_id) VALUES (?1, ?2, ?3) \
         ON CONFLICT DO NOTHING",
    )?
    .execute(params![
        community.as_bytes(),
        member.as_bytes(),
        role.as_bytes()
    ])?;
    Ok(())
}

/// Removes `role` from `member`; returns whether it was held.
///
/// # Errors
/// SQLite errors.
pub fn remove(
    conn: &Connection,
    community: CommunityId,
    member: MemberId,
    role: RoleId,
) -> rusqlite::Result<bool> {
    let n = conn
        .prepare_cached(
            "DELETE FROM member_roles WHERE community_id = ?1 AND member_id = ?2 AND role_id = ?3",
        )?
        .execute(params![
            community.as_bytes(),
            member.as_bytes(),
            role.as_bytes()
        ])?;
    Ok(n > 0)
}

/// The roles `member` holds in `community`, excluding the implicit `@everyone`, ordered by
/// role position. The statement is cached (read per recipient by the distributor).
///
/// # Errors
/// SQLite errors, or a stored id of the wrong length.
pub fn list(
    conn: &Connection,
    community: CommunityId,
    member: MemberId,
) -> rusqlite::Result<Vec<RoleId>> {
    let mut stmt = conn.prepare_cached(
        "SELECT mr.role_id FROM member_roles mr \
         JOIN roles r ON r.community_id = mr.community_id AND r.role_id = mr.role_id \
         WHERE mr.community_id = ?1 AND mr.member_id = ?2 ORDER BY r.position",
    )?;
    stmt.query_map(params![community.as_bytes(), member.as_bytes()], |row| {
        sql::id(row, 0)
    })?
    .collect()
}

/// The `(member, role)` pairs `members` hold in `community`, excluding `@everyone`, in no
/// particular order; a role that no longer exists may be listed (callers look roles up). One
/// statement per 64 members.
///
/// # Errors
/// SQLite errors, or a stored id of the wrong length.
pub fn list_many(
    conn: &Connection,
    community: CommunityId,
    members: &[MemberId],
) -> rusqlite::Result<Vec<(MemberId, RoleId)>> {
    let sql = format!(
        "SELECT member_id, role_id FROM member_roles \
         WHERE community_id = ?1 AND member_id IN ({})",
        batch::placeholders(2)
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut out = Vec::new();
    for chunk in batch::chunks(members) {
        let args = std::iter::once(community.as_bytes().as_slice()).chain(chunk);
        for row in stmt.query_map(params_from_iter(args), |r| {
            Ok((sql::id(r, 0)?, sql::id(r, 1)?))
        })? {
            out.push(row?);
        }
    }
    Ok(out)
}
