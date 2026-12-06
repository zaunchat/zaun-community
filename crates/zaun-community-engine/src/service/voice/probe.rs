//! The voice probe the host runs for a connection (specification §8.12).

use rusqlite::Connection;
use zaun_community_protocol::event::{Event, VoiceUpdated};
use zaun_community_protocol::ids::CommunityId;

use crate::repo::voice::ParticipantRecord;
use crate::service::voice::shared::{live, participant};
use crate::service::{Audience, LiveEvent, ServiceError};

/// The member's own `voice.updated`, unchanged, to the member alone: the probe the host
/// sends a voice participant whose connection has been quiet, so that a client still there
/// acks it (§10.5) and one whose tab closed is found out (specification §8.12).
///
/// # Errors
/// SQLite or serialisation errors.
pub fn probe(
    tx: &Connection,
    c: CommunityId,
    rec: &ParticipantRecord,
    now: u64,
) -> Result<LiveEvent, ServiceError> {
    let event = Event::VoiceUpdated(VoiceUpdated {
        channel_id: rec.channel,
        participant: participant(tx, c, rec, false)?,
    });
    live(
        c,
        Some(rec.channel),
        Audience::Members(vec![rec.member]),
        &event,
        None,
        now,
    )
}
