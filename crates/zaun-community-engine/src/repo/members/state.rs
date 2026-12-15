//! Member lookups and state transitions beyond plain insert/get (specification §6.4).

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::ids::{CommunityId, MemberId};
use zaun_community_protocol::model::MembershipState;

use crate::repo::members::MemberRecord;
use crate::repo::sql;

/// The member of `c` registered with member-key hash `hash`, if any.
///
/// # Errors
/// SQLite errors.
pub fn by_key_hash(
    conn: &Connection,
    c: CommunityId,
    hash: &[u8; 32],
) -> rusqlite::Result<Option<MemberId>> {
    conn.prepare_cached(
        "SELECT member_id FROM members WHERE community_id = ?1 AND member_key_hash = ?2",
    )?
    .query_row(params![c.as_bytes(), hash], |row| sql::id(row, 0))
    .optional()
}

/// Whether member-key hash `hash` is banned in `c`.
///
/// # Errors
/// SQLite errors.
pub fn is_banned(
    conn: &Connection,
    c: CommunityId,
    hash: &[u8; 32],
    now: u64,
) -> rusqlite::Result<bool> {
    conn.prepare_cached(
        "SELECT count(*) FROM bans WHERE community_id = ?1 AND member_key_hash = ?2 \
         AND (expires_at IS NULL OR expires_at > ?3)",
    )?
    .query_row(params![c.as_bytes(), hash, sql::int(now)?], |row| {
        row.get::<_, i64>(0)
    })
    .map(|n| n > 0)
}

/// The members of `c` in any of `states`, by id: read from the covering index
/// `members_by_state (community_id, state, member_id)` alone, one range per state.
///
/// # Errors
/// SQLite errors.
pub fn ids_in(
    conn: &Connection,
    c: CommunityId,
    states: &[MembershipState],
) -> rusqlite::Result<Vec<MemberId>> {
    let mut stmt = conn.prepare_cached(
        "SELECT member_id FROM members \
         WHERE community_id = ?1 AND state = ?2",
    )?;
    let mut out = Vec::new();
    for state in states {
        let rows = stmt.query_map(
            params![c.as_bytes(), sql::membership_state(*state)],
            |row| sql::id(row, 0),
        )?;
        for id in rows {
            out.push(id?);
        }
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// The membership state of member `m` of `c`, if it exists: one indexed row (the statement
/// is cached, for `message.send`'s mention filter).
///
/// # Errors
/// SQLite errors, or a stored state that does not decode.
pub fn state_of(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
) -> rusqlite::Result<Option<MembershipState>> {
    conn.prepare_cached("SELECT state FROM members WHERE community_id = ?1 AND member_id = ?2")?
        .query_row(params![c.as_bytes(), m.as_bytes()], |row| {
            sql::text(row, 0, sql::parse_membership_state)
        })
        .optional()
}

/// Re-admits a member that left: its row takes `rec`'s admission fields and the member key
/// `key` (ADR-0016: nothing of the old state is restored; the caller already removed roles
/// and floors; [`forget`] cleared the key, which `key` brings back: it hashes to the same
/// row).
///
/// # Errors
/// SQLite errors.
pub fn readmit(
    conn: &Connection,
    c: CommunityId,
    rec: &MemberRecord,
    key: &[u8],
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE members SET member_key = ?14, nickname = ?3, state = ?4, \
         state_before_suspension = NULL, \
         exit_reason = NULL, requested_at = ?5, joined_at = ?6, approved_at = NULL, \
         approved_by = NULL, probation_until = ?7, suspended_until = NULL, left_at = NULL, \
         timeout_until = NULL, invited_by_invite = ?8, sponsor_member_id = ?9, \
         admission_waiting_s = ?10, admission_probation_s = ?11, admission_activity_min = ?12, \
         admission_newcomer = ?13 WHERE community_id = ?1 AND member_id = ?2",
    )?
    .execute(params![
        c.as_bytes(),
        rec.member_id.as_bytes(),
        rec.nickname,
        sql::membership_state(rec.state),
        sql::int(rec.requested_at)?,
        sql::opt_int(rec.joined_at)?,
        sql::opt_int(rec.probation_until)?,
        rec.invited_by_invite.as_ref().map(|i| *i.as_bytes()),
        rec.sponsor_member_id.as_ref().map(MemberId::as_bytes),
        sql::opt_int(rec.admission.waiting_s)?,
        sql::opt_int(rec.admission.probation_s)?,
        rec.admission.activity_min,
        rec.admission.newcomer.map(Permissions::to_i64),
        key,
    ])?;
    Ok(())
}

/// Forgets what a member who left or was kicked brought with it: its nickname, how it was
/// invited and by whom, its custom status, its avatar, bio and banner, and its member key. `member_key_hash` stays, so a
/// ban still matches the key and the same key comes back to the same row ([`readmit`]).
///
/// # Errors
/// SQLite errors.
pub fn forget(conn: &Connection, c: CommunityId, m: MemberId) -> rusqlite::Result<()> {
    // SPEC: schema.md keeps "the member key ... for ban enforcement"; the hash is what bans
    // and re-admission match, so the key itself (2 KB of public key) is not needed once gone.
    conn.prepare_cached(
        "UPDATE members SET nickname = NULL, invited_by_invite = NULL, \
         sponsor_member_id = NULL, member_key = X'' WHERE community_id = ?1 AND member_id = ?2",
    )?
    .execute(params![c.as_bytes(), m.as_bytes()])?;
    conn.prepare_cached("DELETE FROM member_status WHERE community_id = ?1 AND member_id = ?2")?
        .execute(params![c.as_bytes(), m.as_bytes()])?;
    super::avatar::forget(conn, c, m)?;
    super::profile::forget(conn, c, m)
}

/// Moves a member to `left` (`community.leave`) and drops what membership granted: role
/// assignments, read floors, slowmode rows and a pending request; then [`forget`]s it.
///
/// # Errors
/// SQLite errors.
pub fn leave(conn: &Connection, c: CommunityId, m: MemberId, now: u64) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE members SET state = 'left', exit_reason = 'left', left_at = ?3, \
         state_before_suspension = NULL, probation_until = NULL \
         WHERE community_id = ?1 AND member_id = ?2",
    )?
    .execute(params![c.as_bytes(), m.as_bytes(), sql::int(now)?])?;
    for table in [
        "member_roles",
        "member_channel_floor",
        "slowmode_state",
        "membership_requests",
    ] {
        conn.prepare_cached(&format!(
            "DELETE FROM {table} WHERE community_id = ?1 AND member_id = ?2"
        ))?
        .execute(params![c.as_bytes(), m.as_bytes()])?;
    }
    forget(conn, c, m)
}

/// Queues member `m` for approval (`membership_requests`).
///
/// # Errors
/// SQLite errors.
pub fn request(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
    via: Option<zaun_community_protocol::ids::InviteId>,
    now: u64,
    expires: u64,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "INSERT OR REPLACE INTO membership_requests (community_id, member_id, via_invite, \
         created_at, expires_at) VALUES (?1, ?2, ?3, ?4, ?5)",
    )?
    .execute(params![
        c.as_bytes(),
        m.as_bytes(),
        via.map(|i| *i.as_bytes()),
        sql::int(now)?,
        sql::int(expires)?
    ])?;
    Ok(())
}

/// How many members of `c` are admitted: `probation`, `active` or `suspended` (the states
/// `member.list` shows to everyone).
///
/// # Errors
/// SQLite errors.
pub fn admitted_count(conn: &Connection, c: CommunityId) -> rusqlite::Result<u32> {
    let n: i64 = conn.query_row(
        "SELECT count(*) FROM members WHERE community_id = ?1 \
         AND state IN ('probation', 'active', 'suspended')",
        params![c.as_bytes()],
        |row| row.get(0),
    )?;
    Ok(u32::try_from(n).unwrap_or(u32::MAX))
}
