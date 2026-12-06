//! `dm.close` (specification §8.15).

use zaun_community_protocol::command::dm::Close;
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::event::{DmClosed, Event};

use crate::repo::dms;
use crate::service::{Audience, Ctx, Handled, ok};

/// `dm.close`: hides the DM for the actor; `dm.closed` to its own stream. A member who
/// closes a DM also stops the bot from writing into it until the member opens it again.
pub(crate) fn close(ctx: &mut Ctx<'_>, body: &Close) -> Handled {
    let actor = ctx.actor()?.clone();
    let c = actor.community;
    let d = dms::get(ctx.tx, c, body.channel_id)?
        .filter(|d| d.bot_member == actor.id() || d.member_id == actor.id())
        .ok_or_else(ErrorBody::not_found)?;
    dms::set_closed(ctx.tx, c, d.channel_id, d.bot_member == actor.id(), true)?;
    let event = Event::DmClosed(DmClosed {
        channel_id: d.channel_id,
    });
    ctx.emit_member(&Audience::Members(vec![actor.id()]), &event)?;
    ok(&Empty {})
}
