//! `voice.update` (specification §8.12).

use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::command::voice::Update;

use crate::prelude::*;
use crate::repo::voice;
use crate::service::voice::shared::{bot_voice, not_in_voice, updated};

/// `voice.update`: the member's own mute, deafen, camera video and screen share. A hosted bot
/// never undeafens. Turning video or screen share on needs `STREAM` in the channel; turning
/// either off never does.
///
/// # Errors
/// `CONFLICT{invalid_state}` outside voice, `BAD_REQUEST{self_deaf}` for a hosted bot that
/// undeafens, `FORBIDDEN{missing: STREAM}` (`TIMED_OUT` while timed out), `NOT_FOUND`,
/// `INTERNAL`.
pub fn update(ctx: &mut Ctx<'_>, body: &Update) -> Handled {
    let actor = ctx.actor()?.clone();
    let c = actor.community;
    let mut rec = voice::get(ctx.tx, c, actor.id())?.ok_or_else(not_in_voice)?;
    if body.self_deaf == Some(false)
        && bot_voice(ctx.tx, c, rec.member, None)?.is_some_and(|b| b.hosted)
    {
        return Err(ErrorBody::bad_request(Some("self_deaf")).into());
    }
    if body.self_video == Some(true) || body.self_stream == Some(true) {
        let view = ctx.visible_channel(rec.channel)?;
        let resolved = ctx.chp(&view)?;
        resolved.require(P::STREAM).map_err(|d| ctx.deny(&d))?;
    }
    rec.self_mute = body.self_mute.unwrap_or(rec.self_mute);
    rec.self_deaf = body.self_deaf.unwrap_or(rec.self_deaf);
    rec.self_video = body.self_video.unwrap_or(rec.self_video);
    rec.self_stream = body.self_stream.unwrap_or(rec.self_stream);
    voice::set_self(ctx.tx, c, rec.member, rec.self_mute, rec.self_deaf)?;
    voice::set_media(ctx.tx, c, rec.member, rec.self_video, rec.self_stream)?;
    let event = updated(ctx.tx, c, &rec, Some(actor.id()), ctx.now_ms)?;
    ctx.live.push(event);
    ok(&Empty {})
}
