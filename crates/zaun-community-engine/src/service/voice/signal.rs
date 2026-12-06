//! `voice.signal` (specification §8.12): relayed to the one participant it names.

use zaun_community_protocol::command::voice::Signal;
use zaun_community_protocol::event::VoiceSignal;

use crate::prelude::*;
use crate::service::voice::shared::peer;

/// `voice.signal`: relays `data` to one other participant of the same channel, live.
///
/// # Errors
/// `CONFLICT{invalid_state}` outside voice, `NOT_FOUND` for anyone else (or a stale
/// `voice_session`), `INTERNAL`.
pub fn signal(ctx: &mut Ctx<'_>, body: &Signal) -> Handled {
    let (me, other) = peer(ctx, body.to)?;
    let other = other
        .filter(|p| p.session == body.voice_session)
        .ok_or_else(ErrorBody::not_found)?;
    let event = Event::VoiceSignal(VoiceSignal {
        from: me.member,
        voice_session: me.session,
        data: body.data.clone(),
    });
    ctx.emit_live(Audience::Members(vec![other.member]), &event)?;
    ok(&Empty {})
}
