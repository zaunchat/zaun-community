//! Who may learn who reported (permissions §4.6, S12): the reporter itself, the owner, and a
//! moderator ranking strictly above the reported member. Anyone else sees `reporter_id: null`,
//! so a moderator at or below the reported member cannot pass the name on for retaliation.

use rusqlite::Connection;
use zaun_community_protocol::ids::{CommunityId, MemberId};
use zaun_community_protocol::permissions::Top;

use crate::service::Actor;
use crate::service::moderation::mod_reports::ReportRow;

/// The `reporter_id` `viewer` gets for `row` at `now`.
///
/// # Errors
/// SQLite errors.
pub(super) fn reporter_for(
    tx: &Connection,
    c: CommunityId,
    row: &ReportRow,
    viewer: &Actor,
    now: u64,
) -> rusqlite::Result<Option<MemberId>> {
    if viewer.is_owner || viewer.id() == row.reporter {
        return Ok(Some(row.reporter));
    }
    // A reported member that is gone holds no role any more: position 0.
    let target =
        Actor::load(tx, c, row.target_member, now)?.map_or(Top::Position(0), |t| t.party(now).top);
    Ok((viewer.party(now).top > target).then_some(row.reporter))
}
