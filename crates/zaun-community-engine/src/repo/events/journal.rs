//! Member-stream journaling for whole membership states at once: one statement per state
//! instead of a counter update and an insert per member.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::ids::{CommunityId, MemberId};
use zaun_community_protocol::model::MembershipState;

use crate::repo::sql;

/// Whether `c` has a member in one of `states` other than `except`.
///
/// # Errors
/// SQLite errors.
pub fn any_in(
    conn: &Connection,
    c: CommunityId,
    states: &[MembershipState],
    except: Option<MemberId>,
) -> rusqlite::Result<bool> {
    let mut stmt = conn.prepare_cached(
        "SELECT 1 FROM members WHERE community_id = ?1 AND state = ?2 AND member_id IS NOT ?3 \
         LIMIT 1",
    )?;
    for state in states {
        let found = stmt
            .query_row(
                params![
                    c.as_bytes(),
                    sql::membership_state(*state),
                    except.map(|m| m.as_bytes().to_vec())
                ],
                |_| Ok(()),
            )
            .optional()?;
        if found.is_some() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Journals event `event_id` into the stream of every member of `c` in `states` but
/// `except`, each at its next `member_seq`, and advances their counters: what
/// [`super::journal`] after `counters::next_member` does per member, for all of them.
/// Members without a counter row (none after admission) are left out. Returns how many.
///
/// # Errors
/// SQLite errors.
pub fn journal_states(
    conn: &Connection,
    c: CommunityId,
    states: &[MembershipState],
    except: Option<MemberId>,
    event_id: i64,
) -> rusqlite::Result<usize> {
    let mut insert = conn.prepare_cached(
        "INSERT INTO member_stream (community_id, member_id, member_seq, event_id) \
         SELECT mc.community_id, mc.member_id, mc.next_seq, ?4 \
         FROM members m JOIN member_counters mc \
           ON mc.community_id = m.community_id AND mc.member_id = m.member_id \
         WHERE m.community_id = ?1 AND m.state = ?2 AND m.member_id IS NOT ?3",
    )?;
    let except = except.map(|m| m.as_bytes().to_vec());
    let mut n = 0;
    for state in states {
        n += insert.execute(params![
            c.as_bytes(),
            sql::membership_state(*state),
            except,
            event_id
        ])?;
    }
    conn.prepare_cached(
        "UPDATE member_counters SET next_seq = next_seq + 1 \
         WHERE community_id = ?1 AND member_id IN \
           (SELECT member_id FROM member_stream WHERE event_id = ?2)",
    )?
    .execute(params![c.as_bytes(), event_id])?;
    Ok(n)
}
