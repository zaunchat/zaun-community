//! A voice channel's participants as the wire shows them (specification §8.12).

use rusqlite::Connection;
use zaun_community_protocol::command::object::VoiceParticipant;
use zaun_community_protocol::ids::{ChannelId, CommunityId};

use crate::repo::voice;
use crate::service::ServiceError;
use crate::service::voice::shared::participant;

/// The channel's current participants without key packages, for `sync.snapshot`.
///
/// # Errors
/// SQLite errors.
pub fn roster(
    tx: &Connection,
    c: CommunityId,
    ch: ChannelId,
) -> Result<Vec<VoiceParticipant>, ServiceError> {
    voice::in_channel(tx, c, ch)?
        .iter()
        .map(|r| participant(tx, c, r, false))
        .collect()
}
