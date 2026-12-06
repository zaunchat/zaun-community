//! Ending the stays of members who lost access or their connection (specification §8.12).

use rusqlite::Connection;
use zaun_community_protocol::event::VoiceLeftReason;
use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::repo::voice;
use crate::repo::voice::ParticipantRecord;
use crate::service::voice::shared::{end_stay, may_stay, updated};
use crate::service::{Actor, ChannelView, LiveEvent, ServiceError};

/// Ends the stays in `c` that may no longer last, and announces changed `can_speak` values:
/// a member no longer admitted, a bot without its `voice` grant, a channel gone or no longer
/// visible, `CONNECT` lost (timeout, lockdown, roles, overrides), or a stay whose joining
/// connection closed or no longer binds the member (`live(member, conn_id)` answers that).
/// Runs after every command that can change access, when a connection closes, and once a
/// second.
///
/// # Errors
/// SQLite or serialisation errors.
pub fn reconcile(
    tx: &Connection,
    c: CommunityId,
    now: u64,
    live_conn: impl Fn(MemberId, i64) -> bool,
) -> Result<Vec<LiveEvent>, ServiceError> {
    let mut out = Vec::new();
    for rec in voice::of_community(tx, c)? {
        let actor = Actor::load(tx, c, rec.member, now)?;
        let view = ChannelView::load(tx, c, rec.channel)?;
        let speak = match actor.as_ref().zip(view.as_ref()) {
            Some((a, v)) => may_stay(tx, a, v, now)?,
            None => None,
        };
        // Lost access first: a kick or ban also closes the connection.
        let reason = match speak {
            None => VoiceLeftReason::Access,
            Some(_) if !live_conn(rec.member, rec.conn_id) => VoiceLeftReason::Disconnected,
            Some(speak) if speak == rec.can_speak => continue,
            Some(speak) => {
                voice::set_can_speak(tx, c, rec.member, speak)?;
                let rec = ParticipantRecord {
                    can_speak: speak,
                    ..rec
                };
                out.push(updated(tx, c, &rec, None, now)?);
                continue;
            }
        };
        out.push(end_stay(tx, c, &rec, (reason, None), None, now)?);
    }
    Ok(out)
}
