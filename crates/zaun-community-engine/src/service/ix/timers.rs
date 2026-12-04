//! The interaction timers (§8.14): an interaction still waiting 3 s after it arrived fails
//! (`interaction.failed{reason: "timeout"}` to the invoker); rows past their 15 minutes go.

use rusqlite::Connection;
use zaun_community_protocol::event::{Event, FailReason, InteractionFailed};

use super::super::event_json::envelope;
use super::super::{Audience, LiveEvent, ServiceError};
use crate::repo::interactions;

/// Fails overdue interactions and deletes expired ones; returns the live events to push.
///
/// # Errors
/// SQLite and serialisation errors.
pub(crate) fn interaction_timers(
    tx: &Connection,
    now: u64,
) -> Result<Vec<LiveEvent>, ServiceError> {
    let mut out = Vec::new();
    for (c, mut row) in interactions::overdue(tx, now)? {
        row.state = "failed".to_owned();
        interactions::save(tx, c, &row)?;
        let event = Event::InteractionFailed(InteractionFailed {
            interaction_id: row.id,
            reason: FailReason::Timeout,
        });
        let json = envelope(&event, c, Some(row.channel_id), "live", now, None)
            .map_err(|e| ServiceError::Internal(e.to_string()))?;
        out.push(LiveEvent {
            community: c,
            audience: Audience::Members(vec![row.invoker]),
            json,
        });
    }
    interactions::delete_expired(tx, now)?;
    Ok(out)
}
