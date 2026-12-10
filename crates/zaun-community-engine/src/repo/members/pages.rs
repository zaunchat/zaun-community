//! `member.list` pages (specification §8.3): by member id, or by join time for triage after
//! a raid (S11, index `members_by_join` of migration 0021).

use rusqlite::{Connection, ToSql, params};
use zaun_community_protocol::command::member::MemberOrder;
use zaun_community_protocol::ids::{CommunityId, MemberId, RoleId};

use crate::repo::columns::{id, int};

/// What one `member.list` page asks for.
#[derive(Debug, Clone)]
pub struct PageQuery {
    /// The last member of the previous page.
    pub after: Option<MemberId>,
    /// The most ids returned.
    pub limit: u32,
    /// Include `pending` members.
    pub with_pending: bool,
    /// Page order.
    pub order: MemberOrder,
    /// Only members whose join time (`joined_at`, or `requested_at` while pending) is later.
    pub joined_after: Option<u64>,
    /// Only members holding this role (never `@everyone`).
    pub role: Option<RoleId>,
    /// Only members whose nickname, lowercased, starts with this (already lowercased).
    pub name_prefix: Option<String>,
}

/// The states `member.list` shows, plus `pending` when `?3`.
const STATES: &str =
    "(state IN ('probation', 'active', 'suspended') OR (?3 AND state = 'pending'))";

/// A member's join time, as `members_by_join` indexes it.
const JOINED: &str = "coalesce(joined_at, requested_at)";

/// Up to `q.limit` members of `c` after `q.after`, in `q.order`: `probation`, `active` and
/// `suspended` members, plus `pending` ones when `q.with_pending`, holding `q.role` and named
/// with `q.name_prefix` when given. By join time, an `after` that names no member of `c`
/// gives an empty page.
///
/// A name prefix is matched in Rust (Unicode lowercase, which SQLite's `LIKE` is not): the
/// rows are read in page order until the page is full, so a rare prefix reads the members
/// after `after`.
///
/// # Errors
/// SQLite errors.
pub fn page(conn: &Connection, c: CommunityId, q: &PageQuery) -> rusqlite::Result<Vec<MemberId>> {
    let sql = match q.order {
        MemberOrder::Id => format!(
            "SELECT member_id, nickname FROM members WHERE community_id = ?1 \
             AND member_id > ?2 AND {STATES} AND {JOINED} > ?5 AND {ROLE} AND {NAMED} \
             ORDER BY member_id LIMIT ?4"
        ),
        MemberOrder::Joined => format!(
            "SELECT member_id, nickname FROM members WHERE community_id = ?1 AND {STATES} \
             AND {JOINED} > ?5 AND {ROLE} AND {NAMED} AND (?6 = 0 OR ({JOINED}, member_id) > \
             (SELECT {JOINED}, member_id FROM members WHERE community_id = ?1 \
             AND member_id = ?2)) ORDER BY {JOINED}, member_id LIMIT ?4"
        ),
    };
    let after = q.after.map_or([0u8; 16], |a| *a.as_bytes());
    let since = match q.joined_after {
        Some(t) => int(t)?,
        None => -1,
    };
    let role = q.role.map(|r| r.as_bytes().to_vec());
    let prefix = q.name_prefix.as_deref();
    // With a prefix the SQL limit cannot count matches: read until the page is full.
    let sql_limit: i64 = if prefix.is_some() {
        -1
    } else {
        i64::from(q.limit)
    };
    let mut stmt = conn.prepare_cached(&sql)?;
    // `?6` is only in the join-order query; an unused parameter is still bound.
    let args: &[&dyn ToSql] = params![
        c.as_bytes(),
        after,
        q.with_pending,
        sql_limit,
        since,
        q.after.is_some(),
        role,
        prefix.is_some()
    ];
    let rows = stmt.query_map(args, |row| {
        Ok((
            id(row, 0, MemberId::from_slice)?,
            row.get::<_, Option<String>>(1)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        if out.len() >= q.limit as usize {
            break;
        }
        let (m, nickname) = row?;
        let matches =
            prefix.is_none_or(|p| nickname.is_some_and(|n| n.to_lowercase().starts_with(p)));
        if matches {
            out.push(m);
        }
    }
    Ok(out)
}

/// The `member_roles` filter: `?7` is the role, or null for none.
const ROLE: &str = "(?7 IS NULL OR EXISTS (SELECT 1 FROM member_roles r \
    WHERE r.community_id = ?1 AND r.member_id = members.member_id AND r.role_id = ?7))";

/// With a name prefix (`?8`), only members with a nickname: an empty display name matches
/// no prefix of one scalar or more.
const NAMED: &str = "(?8 = 0 OR nickname IS NOT NULL)";
