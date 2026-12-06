//! `voice.leave` (specification §8.12).

use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::event::VoiceLeftReason;

use crate::repo::voice;
use crate::service::voice::shared::end_stay;
use crate::service::{Ctx, Handled, ok};

/// `voice.leave`: ends the member's stay, if any.
///
/// # Errors
/// `INTERNAL`.
pub fn leave(ctx: &mut Ctx<'_>) -> Handled {
    let actor = ctx.actor()?.clone();
    if let Some(rec) = voice::get(ctx.tx, actor.community, actor.id())? {
        let left = end_stay(
            ctx.tx,
            actor.community,
            &rec,
            (VoiceLeftReason::Left, None),
            Some(actor.id()),
            ctx.now_ms,
        )?;
        ctx.live.push(left);
    }
    ok(&Empty {})
}
