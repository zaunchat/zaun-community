//! `invite.uses` (specification §8.6).

#[path = "../repo/rx_invite_uses.rs"]
mod rx_invite_uses;

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::Command;
use zaun_community_protocol::command::invite::{UsePage, Uses};
use zaun_community_protocol::command::object::InviteUse;
use zaun_community_protocol::envelope::ErrorBody;

use crate::repo::invites;
use crate::service::{Ctx, Handled, ok};

/// Routes this group's commands.
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::InviteUses(b) => uses(ctx, b),
        _ => crate::service::not_yet(),
    }
}

/// `invite.uses`: `MANAGE_INVITES`; the members admitted through the invitation (pending
/// requests included, as they count as uses), by member id, with `next`. Revoked and expired
/// invitations stay queryable.
///
/// SPEC: an invitation that opens on a channel the actor cannot see is `NOT_FOUND`, as
/// entries about hidden channels are omitted elsewhere (permissions §7). `joined_at` of a
/// still-pending member is its request time.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `NOT_FOUND`, `INTERNAL`.
pub fn uses(ctx: &mut Ctx<'_>, body: &Uses) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    let invite = invites::get(ctx.tx, c, body.invite_id)?.ok_or_else(ErrorBody::not_found)?;
    if let Some(ch) = invite.channel_id {
        ctx.visible_channel(ch)?;
    }
    let mut rows = rx_invite_uses::page(ctx.tx, c, body.invite_id, body.after, body.limit + 1)?;
    let more = rows.len() > body.limit as usize;
    rows.truncate(body.limit as usize);
    let next = rows.last().filter(|_| more).map(|r| r.0);
    let members = rows
        .into_iter()
        .map(|(member_id, joined_at, state)| InviteUse {
            member_id,
            joined_at,
            state,
        })
        .collect();
    ok(&UsePage { members, next })
}
