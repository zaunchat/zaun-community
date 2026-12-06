//! `member.list` pages (specification §8.3): by member id, or by join time for triage after
//! a raid (S11, index `members_by_join` of migration 0021).

use rusqlite::{Connection, ToSql, params};
use zaun_community_protocol::command::member::MemberOrder;
use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::service::member::mr_sql::{id, int};

/// What one `member.list` page asks for.
#[derive(Debug, Clone, Copy)]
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
}

/// The states `member.list` shows, plus `pending` when `?3`.
const STATES: &str =
    "(state IN ('probation', 'active', 'suspended') OR (?3 AND state = 'pending'))";

/// A member's join time, as `members_by_join` indexes it.
const JOINED: &str = "coalesce(joined_at, requested_at)";

/// Up to `q.limit` members of `c` after `q.after`, in `q.order`: `probation`, `active` and
/// `suspended` members, plus `pending` ones when `q.with_pending`. By join time, an `after`
/// that names no member of `c` gives an empty page.
///
/// # Errors
/// SQLite errors.
pub fn page(conn: &Connection, c: CommunityId, q: &PageQuery) -> rusqlite::Result<Vec<MemberId>> {
    let sql = match q.order {
        MemberOrder::Id => format!(
            "SELECT member_id FROM members WHERE community_id = ?1 AND member_id > ?2 \
             AND {STATES} AND {JOINED} > ?5 ORDER BY member_id LIMIT ?4"
        ),
        MemberOrder::Joined => format!(
            "SELECT member_id FROM members WHERE community_id = ?1 AND {STATES} \
             AND {JOINED} > ?5 AND (?6 = 0 OR ({JOINED}, member_id) > \
             (SELECT {JOINED}, member_id FROM members WHERE community_id = ?1 \
             AND member_id = ?2)) ORDER BY {JOINED}, member_id LIMIT ?4"
        ),
    };
    let after = q.after.map_or([0u8; 16], |a| *a.as_bytes());
    let since = match q.joined_after {
        Some(t) => int(t)?,
        None => -1,
    };
    let mut stmt = conn.prepare_cached(&sql)?;
    let args = params![
        c.as_bytes(),
        after,
        q.with_pending,
        q.limit,
        since,
        q.after.is_some()
    ];
    // `?6` is only in the join-order query.
    let args: &[&dyn ToSql] = match q.order {
        MemberOrder::Id => &args[..5],
        MemberOrder::Joined => args,
    };
    stmt.query_map(args, |row| id(row, 0, MemberId::from_slice))?
        .collect()
}
