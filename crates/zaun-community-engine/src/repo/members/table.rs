//! The `members` rows: insert, get (one or many) and the key lookup.

use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::ids::{BotId, CommunityId, InviteId, MemberId};

use crate::repo::members::record::{AdmissionOverride, ExitReason, MemberRecord};
use crate::repo::{batch, sql};

/// Every column a load reads: not `member_key`, which only [`key`] reads.
const COLUMNS: &str = "member_id, member_key_hash, nickname, state, \
    state_before_suspension, exit_reason, requested_at, joined_at, approved_at, approved_by, \
    probation_until, suspended_until, left_at, timeout_until, invited_by_invite, \
    sponsor_member_id, bot_id, admission_waiting_s, admission_probation_s, \
    admission_activity_min, admission_newcomer";

/// Inserts `rec` with its canonical member key `key` into `community`.
///
/// # Errors
/// SQLite errors: an unknown community or approver/sponsor (foreign keys), a duplicate
/// `member_id` or `member_key_hash` in this community, or a failed `CHECK`.
pub fn insert(
    conn: &Connection,
    community: CommunityId,
    rec: &MemberRecord,
    key: &[u8],
) -> rusqlite::Result<()> {
    let sql = format!(
        "INSERT INTO members (community_id, member_key, {COLUMNS}) VALUES \
         (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, \
         ?20, ?21, ?22, ?23)"
    );
    conn.prepare_cached(&sql)?.execute(params![
        community.as_bytes(),
        key,
        rec.member_id.as_bytes(),
        rec.member_key_hash,
        rec.nickname,
        sql::membership_state(rec.state),
        rec.state_before_suspension.map(sql::membership_state),
        rec.exit_reason.map(ExitReason::as_str),
        sql::int(rec.requested_at)?,
        sql::opt_int(rec.joined_at)?,
        sql::opt_int(rec.approved_at)?,
        rec.approved_by.as_ref().map(MemberId::as_bytes),
        sql::opt_int(rec.probation_until)?,
        sql::opt_int(rec.suspended_until)?,
        sql::opt_int(rec.left_at)?,
        sql::opt_int(rec.timeout_until)?,
        rec.invited_by_invite.as_ref().map(InviteId::as_bytes),
        rec.sponsor_member_id.as_ref().map(MemberId::as_bytes),
        rec.bot_id.as_ref().map(BotId::as_bytes),
        sql::opt_int(rec.admission.waiting_s)?,
        sql::opt_int(rec.admission.probation_s)?,
        rec.admission.activity_min,
        rec.admission.newcomer.map(Permissions::to_i64),
    ])?;
    Ok(())
}

/// Member `member` of `community`. The same bytes in another community are another member
/// (specification §2), so a lookup under the wrong community finds nothing. The statement is
/// cached: the distributor reads one member per recipient.
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn get(
    conn: &Connection,
    community: CommunityId,
    member: MemberId,
) -> rusqlite::Result<Option<MemberRecord>> {
    conn.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM members WHERE community_id = ?1 AND member_id = ?2"
    ))?
    .query_row(params![community.as_bytes(), member.as_bytes()], decode)
    .optional()
}

/// The rows of `members` in `community`, as [`get`] reads each, in no particular order;
/// ids with no row are left out. One statement per 64 ids (the distributor reads every
/// recipient of a channel event at once).
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn get_many(
    conn: &Connection,
    community: CommunityId,
    members: &[MemberId],
) -> rusqlite::Result<Vec<MemberRecord>> {
    let sql = format!(
        "SELECT {COLUMNS} FROM members WHERE community_id = ?1 AND member_id IN ({})",
        batch::placeholders(2)
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let mut out = Vec::with_capacity(members.len());
    for chunk in batch::chunks(members) {
        let args = std::iter::once(community.as_bytes().as_slice()).chain(chunk);
        for row in stmt.query_map(params_from_iter(args), decode)? {
            out.push(row?);
        }
    }
    Ok(out)
}

/// The canonical member key of member `member` of `community` (empty once it left or was
/// kicked, `member_state::forget`).
///
/// # Errors
/// SQLite errors.
pub fn key(
    conn: &Connection,
    community: CommunityId,
    member: MemberId,
) -> rusqlite::Result<Option<Vec<u8>>> {
    conn.prepare_cached(
        "SELECT member_key FROM members WHERE community_id = ?1 AND member_id = ?2",
    )?
    .query_row(params![community.as_bytes(), member.as_bytes()], |row| {
        row.get(0)
    })
    .optional()
}

fn decode(row: &Row<'_>) -> rusqlite::Result<MemberRecord> {
    Ok(MemberRecord {
        member_id: sql::id(row, 0)?,
        member_key_hash: sql::array(row, 1)?,
        nickname: row.get(2)?,
        state: sql::text(row, 3, sql::parse_membership_state)?,
        state_before_suspension: sql::opt_text(row, 4, sql::parse_membership_state)?,
        exit_reason: sql::opt_text(row, 5, ExitReason::parse)?,
        requested_at: sql::uint(row, 6)?,
        joined_at: sql::opt_uint(row, 7)?,
        approved_at: sql::opt_uint(row, 8)?,
        approved_by: sql::opt_id(row, 9)?,
        probation_until: sql::opt_uint(row, 10)?,
        suspended_until: sql::opt_uint(row, 11)?,
        left_at: sql::opt_uint(row, 12)?,
        timeout_until: sql::opt_uint(row, 13)?,
        invited_by_invite: sql::opt_id(row, 14)?,
        sponsor_member_id: sql::opt_id(row, 15)?,
        bot_id: sql::opt_id(row, 16)?,
        admission: AdmissionOverride {
            waiting_s: sql::opt_uint(row, 17)?,
            probation_s: sql::opt_uint(row, 18)?,
            activity_min: row.get(19)?,
            newcomer: row.get::<_, Option<i64>>(20)?.map(Permissions::from_i64),
        },
    })
}
