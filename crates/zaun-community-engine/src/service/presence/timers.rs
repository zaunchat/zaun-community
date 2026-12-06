//! The expiry of custom statuses run by the tick (specification §8.3).

use rusqlite::Connection;
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::repo::members;
use crate::repo::members::status as member_status;
use crate::service::members::view;
use crate::service::members::view::Viewer;
use crate::service::{Audience, LiveEvent, ServiceError, event_envelope};

/// Clears the custom statuses whose time is up; one `member.updated` per member to the rest
/// of its community.
///
/// # Errors
/// SQLite and serialisation failures.
pub(crate) fn status_timers(tx: &Connection, now: u64) -> Result<Vec<LiveEvent>, ServiceError> {
    let mut out = Vec::new();
    for (c, m) in member_status::take_expired(tx, now)? {
        let Some(rec) = members::get(tx, c, m)? else {
            continue;
        };
        let public = view::object(tx, c, &rec, Viewer::PUBLIC)?;
        let json = event_envelope(&Event::MemberUpdated(public), c, None, "live", now, None)
            .map_err(|e| ServiceError::Internal(e.to_string()))?;
        out.push(LiveEvent {
            community: c,
            audience: Audience::Admitted { except: Some(m) },
            json,
        });
    }
    Ok(out)
}

/// The custom-status fields of a member object.
///
/// # Errors
/// SQLite errors.
pub(crate) fn fields(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
) -> rusqlite::Result<(Option<String>, Option<String>, Option<u64>)> {
    Ok(member_status::get(conn, c, m)?
        .map(|s| (s.text, s.emoji, s.expires_at))
        .unwrap_or_default())
}
