//! `voice.moderate` (specification §8.12).

use serde_json::json;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::command::voice::Moderate;
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::event::VoiceLeftReason;
use zaun_community_protocol::permissions::act_on;

use crate::repo::voice;
use crate::service::voice::shared::{
    config, end_stay, may_stay, not_in_voice, updated, voice_channel,
};
use crate::service::{Actor, Ctx, Handled, ok};

/// `voice.moderate`: server mute (`MUTE_MEMBERS`), server deafen (`DEAFEN_MEMBERS`), move or
/// disconnect (`MOVE_MEMBERS`, in both channels for a move), in the target's voice channel
/// (community-wide for a target outside voice); H1 and H2; audited.
///
/// # Errors
/// `UNSUPPORTED_FEATURE`, `NOT_FOUND`, `FORBIDDEN`, `BAD_REQUEST`, `CONFLICT{invalid_state}`
/// (a move or disconnect of a member outside voice, or a move the member could not join),
/// `INTERNAL`.
pub fn moderate(ctx: &mut Ctx<'_>, body: &Moderate) -> Handled {
    let cfg = config(ctx)?;
    let actor = ctx.actor()?.clone();
    let (c, now) = (actor.community, ctx.now_ms);
    let target = Actor::load(ctx.tx, c, body.member_id, now)?
        .filter(|t| t.state().is_admitted())
        .ok_or_else(ErrorBody::not_found)?;
    let mut bits = P::empty();
    if body.server_mute.is_some() {
        bits |= P::MUTE_MEMBERS;
    }
    if body.server_deaf.is_some() {
        bits |= P::DEAFEN_MEMBERS;
    }
    if body.move_to.is_some() || body.disconnect {
        bits |= P::MOVE_MEMBERS;
    }
    let stay = voice::get(ctx.tx, c, target.id())?;
    let view = match &stay {
        Some(s) => Some(ctx.visible_channel(s.channel)?),
        None if body.move_to.is_some() || body.disconnect => return Err(not_in_voice()),
        None => None,
    };
    ctx.require(view.as_ref(), false, bits)?;
    act_on(&actor.party(now), &target.party(now), true).map_err(|d| ctx.deny(&d))?;
    let destination = match body.move_to {
        Some(to) => {
            let dest = voice_channel(ctx, to)?;
            ctx.require(Some(&dest), false, P::MOVE_MEMBERS)?;
            let full = voice::in_channel(ctx.tx, c, to)?.len()
                >= usize::try_from(cfg.mesh_max).unwrap_or(usize::MAX);
            if may_stay(ctx.tx, &target, &dest, now)?.is_none() || full {
                return Err(not_in_voice());
            }
            Some(to)
        }
        None => None,
    };
    let before = voice::moderation(ctx.tx, c, target.id())?;
    let after = (
        body.server_mute.unwrap_or(before.0),
        body.server_deaf.unwrap_or(before.1),
    );
    voice::set_moderation(ctx.tx, c, target.id(), after, now)?;
    if let Some(s) = &stay {
        let ends = match (destination, body.disconnect) {
            (Some(to), _) => Some((VoiceLeftReason::Moved, Some(to))),
            (None, true) => Some((VoiceLeftReason::Disconnect, None)),
            (None, false) => None,
        };
        let event = match ends {
            Some(why) => end_stay(ctx.tx, c, s, why, Some(actor.id()), now)?,
            None => updated(ctx.tx, c, s, Some(actor.id()), now)?,
        };
        ctx.live.push(event);
    }
    ctx.audit(
        "voice.moderate",
        ("member", Some(target.id().as_bytes().to_vec())),
        stay.as_ref().map(|s| s.channel),
        None,
        &json!({
            "server_mute": [before.0, after.0],
            "server_deaf": [before.1, after.1],
            "move_to": destination,
            "disconnect": body.disconnect,
        }),
    )?;
    ok(&Empty {})
}
