//! `voice.keys` (specification §8.12): wrapped keys relayed to the participants they name.

use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::command::voice::Keys;
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::event::{Event, VoiceKeys};

use crate::service::voice::shared::{config, peer};
use crate::service::{Audience, Ctx, Handled, ok};

/// `voice.keys`: relays each wrapped key to its participant, live. Entries for members no
/// longer in the channel are dropped (they may have just left). At most `mesh_max − 1`
/// entries: the body's own check allows the largest mesh any host has.
///
/// # Errors
/// `UNSUPPORTED_FEATURE`, `BAD_REQUEST{keys}` beyond this host's mesh,
/// `CONFLICT{invalid_state}` outside voice, `INTERNAL`.
pub fn keys(ctx: &mut Ctx<'_>, body: &Keys) -> Handled {
    let cfg = config(ctx)?;
    if body.keys.len() >= usize::try_from(cfg.mesh_max).unwrap_or(usize::MAX) {
        return Err(ErrorBody::bad_request(Some("keys")).into());
    }
    for entry in &body.keys {
        let (me, other) = peer(ctx, entry.to)?;
        let Some(other) = other else { continue };
        let event = Event::VoiceKeys(VoiceKeys {
            from: me.member,
            voice_session: me.session,
            epoch: body.epoch,
            sender_keys: body.sender_keys.clone(),
            wrapped: entry.wrapped.clone(),
        });
        ctx.emit_live(Audience::Members(vec![other.member]), &event)?;
    }
    ok(&Empty {})
}
