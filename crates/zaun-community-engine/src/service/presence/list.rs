//! `presence.list` (specification §10.5).

use zaun_community_protocol::command::presence::Presences;

use crate::prelude::*;

/// `presence.list`: who is online, idle or dnd, and doing what.
///
/// # Errors
/// `FORBIDDEN`, `NOT_BOUND`.
pub fn list(ctx: &mut Ctx<'_>) -> Handled {
    let c = ctx.actor()?.community;
    ctx.require(None, false, Permissions::empty())?;
    let presences = ctx.host.presences.borrow().list(c);
    ok(&Presences { presences })
}
