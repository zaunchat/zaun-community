//! `voice.keys.request` (specification §8.12): a participant that has no key for another
//! participant's current epoch asks it to send that epoch again. The host relays the request
//! live to the one participant named, like `voice.signal`; that participant's client answers
//! with a `voice.keys` naming only the requester. Nothing is stored, and a retry is relayed
//! again (not idempotency-recorded). Its own budget per (requester, target) besides the
//! `voice` category bounds how often one member can make another resend (§12).

use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::command::voice::KeysRequest;
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::event::{Event, VoiceKeysRequest};

use crate::service::voice::shared::peer;
use crate::service::{Audience, Ctx, Handled, ok};

/// `voice.keys.request`: relays the request to `to`, another participant of the same
/// channel.
///
/// # Errors
/// `CONFLICT{invalid_state}` outside voice, `NOT_FOUND` for anyone not in the actor's voice
/// channel (or the actor itself), `INTERNAL`.
pub fn request(ctx: &mut Ctx<'_>, body: &KeysRequest) -> Handled {
    let (me, other) = peer(ctx, body.to)?;
    let other = other.ok_or_else(ErrorBody::not_found)?;
    let event = Event::VoiceKeysRequest(VoiceKeysRequest {
        from: me.member,
        voice_session: me.session,
    });
    ctx.emit_live(Audience::Members(vec![other.member]), &event)?;
    ok(&Empty {})
}
