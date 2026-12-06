//! `voice.update` (specification §8.12).

use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::command::voice::Update;
use zaun_community_protocol::envelope::ErrorBody;

use crate::repo::voice;
use crate::service::voice::shared::{bot_voice, not_in_voice, updated};
use crate::service::{Ctx, Handled, ok};

/// `voice.update`: the member's own mute and deafen. A hosted bot never undeafens.
///
/// # Errors
/// `CONFLICT{invalid_state}` outside voice, `BAD_REQUEST{self_deaf}` for a hosted bot that
/// undeafens, `INTERNAL`.
pub fn update(ctx: &mut Ctx<'_>, body: &Update) -> Handled {
    let actor = ctx.actor()?.clone();
    let c = actor.community;
    let mut rec = voice::get(ctx.tx, c, actor.id())?.ok_or_else(not_in_voice)?;
    if body.self_deaf == Some(false)
        && bot_voice(ctx.tx, c, rec.member, None)?.is_some_and(|b| b.hosted)
    {
        return Err(ErrorBody::bad_request(Some("self_deaf")).into());
    }
    rec.self_mute = body.self_mute.unwrap_or(rec.self_mute);
    rec.self_deaf = body.self_deaf.unwrap_or(rec.self_deaf);
    voice::set_self(ctx.tx, c, rec.member, rec.self_mute, rec.self_deaf)?;
    let event = updated(ctx.tx, c, &rec, Some(actor.id()), ctx.now_ms)?;
    ctx.live.push(event);
    ok(&Empty {})
}
