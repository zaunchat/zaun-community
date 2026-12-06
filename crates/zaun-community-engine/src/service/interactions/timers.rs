//! The interaction timers (§8.14): an external bot's interaction still waiting 2.5 s after
//! it arrived is deferred for it (`auto_defer`); any other still waiting 3 s after it arrived
//! fails (`interaction.failed{reason: "timeout"}` to the invoker); rows past their 15 minutes
//! go.

use rusqlite::Connection;
use zaun_community_protocol::event::{Event, FailReason, InteractionFailed};

use crate::repo::interactions;
use crate::service::common::event_json::envelope;
use crate::service::{Audience, LiveEvent, ServiceError};

/// Defers external bots' interactions, fails overdue ones and deletes expired ones;
/// returns the live events to push.
///
/// # Errors
/// SQLite and serialisation errors.
pub(crate) fn interaction_timers(
    tx: &Connection,
    now: u64,
) -> Result<Vec<LiveEvent>, ServiceError> {
    let mut out = crate::service::interactions::auto_defer::auto_defer(tx, now)?;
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
