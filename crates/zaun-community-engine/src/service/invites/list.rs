//! `invite.list` (specification §8.6, permissions §4.7).

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::invite::{List, Page};
use zaun_community_protocol::command::object::InviteSummary;

use crate::repo::invites;
use crate::service::{Ctx, Handled, ok};

/// `invite.list`: every unrevoked invitation with `MANAGE_INVITES`, else the caller's own.
///
/// # Errors
/// `INTERNAL`.
pub fn list(ctx: &mut Ctx<'_>, body: &List) -> Handled {
    let actor = ctx.actor()?;
    let all = ctx.cp()?.has(Permissions::MANAGE_INVITES);
    let creator = (!all).then(|| actor.id());
    let mut rows = invites::list(ctx.tx, actor.community, creator, body.after, body.limit + 1)?;
    let more = rows.len() > body.limit as usize;
    rows.truncate(body.limit as usize);
    let next = rows.last().filter(|_| more).map(|r| r.invite_id);
    let invites = rows
        .into_iter()
        .map(|r| InviteSummary {
            invite_id: r.invite_id,
            creator_id: r.created_by,
            uses: r.uses,
            max_uses: r.max_uses.unwrap_or(0),
            expires_at: r.expires_at,
            channel_id: r.channel_id,
            requires_approval: r.requires_approval,
            sponsored: r.sponsored,
        })
        .collect();
    ok(&Page { invites, next })
}
