//! The `members` table. Rows outlive membership (`left`, `banned`).

use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::ids::{BotId, CommunityId, InviteId, MemberId};

use super::sql;

pub use super::member_record::{AdmissionOverride, ExitReason, MemberRecord};

const COLUMNS: &str = "member_id, member_key, member_key_hash, nickname, state, \
    state_before_suspension, exit_reason, requested_at, joined_at, approved_at, approved_by, \
    probation_until, suspended_until, left_at, timeout_until, invited_by_invite, \
    sponsor_member_id, bot_id, admission_waiting_s, admission_probation_s, \
    admission_activity_min, admission_newcomer";

/// Inserts `rec` into `community`.
///
/// # Errors
/// SQLite errors: an unknown community or approver/sponsor (foreign keys), a duplicate
/// `member_id` or `member_key_hash` in this community, or a failed `CHECK`.
pub fn insert(
    conn: &Connection,
    community: CommunityId,
    rec: &MemberRecord,
) -> rusqlite::Result<()> {
    let sql = format!(
        "INSERT INTO members (community_id, {COLUMNS}) VALUES \
         (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, \
         ?20, ?21, ?22, ?23)"
    );
    conn.prepare_cached(&sql)?.execute(params![
        community.as_bytes(),
        rec.member_id.as_bytes(),
        rec.member_key,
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

fn decode(row: &Row<'_>) -> rusqlite::Result<MemberRecord> {
    Ok(MemberRecord {
        member_id: sql::id(row, 0)?,
        member_key: row.get(1)?,
        member_key_hash: sql::array(row, 2)?,
        nickname: row.get(3)?,
        state: sql::text(row, 4, sql::parse_membership_state)?,
        state_before_suspension: sql::opt_text(row, 5, sql::parse_membership_state)?,
        exit_reason: sql::opt_text(row, 6, ExitReason::parse)?,
        requested_at: sql::uint(row, 7)?,
        joined_at: sql::opt_uint(row, 8)?,
        approved_at: sql::opt_uint(row, 9)?,
        approved_by: sql::opt_id(row, 10)?,
        probation_until: sql::opt_uint(row, 11)?,
        suspended_until: sql::opt_uint(row, 12)?,
        left_at: sql::opt_uint(row, 13)?,
        timeout_until: sql::opt_uint(row, 14)?,
        invited_by_invite: sql::opt_id(row, 15)?,
        sponsor_member_id: sql::opt_id(row, 16)?,
        bot_id: sql::opt_id(row, 17)?,
        admission: AdmissionOverride {
            waiting_s: sql::opt_uint(row, 18)?,
            probation_s: sql::opt_uint(row, 19)?,
            activity_min: row.get(20)?,
            newcomer: row.get::<_, Option<i64>>(21)?.map(Permissions::from_i64),
        },
    })
}
