//! Which events a bot asked for (specification §8.13 "Events").

use rusqlite::Connection;
use zaun_community_protocol::command::object::{BotState, Manifest, bot_events};
use zaun_community_protocol::ids::{CommunityId, MemberId};

/// Whether member `m` is a serving bot (enabled, or running its current version while an
/// update waits in `pending_approval`) that gets events of `kind`: its manifest's `events`
/// name it (or its group, or `*`) and its capabilities allow it.
///
/// # Errors
/// SQLite errors.
pub fn wants_event(
    conn: &Connection,
    community: CommunityId,
    m: MemberId,
    kind: &str,
) -> rusqlite::Result<bool> {
    let Some(row) = super::of_member(conn, community, m)? else {
        return Ok(false);
    };
    if !matches!(row.state, BotState::Enabled | BotState::PendingApproval) {
        return Ok(false);
    }
    let events = row
        .manifest
        .as_deref()
        .and_then(|m| serde_json::from_str::<Manifest>(m).ok())
        .map(|m| m.events)
        .unwrap_or_default();
    Ok(bot_events::wants(&events, &row.grants.capabilities, kind))
}
