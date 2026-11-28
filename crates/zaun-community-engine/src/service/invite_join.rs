//! Helpers of `invite.redeem`: default roles and starting cursors.

use zaun_community_protocol::command::object::{ChannelCursor, Cursors};
use zaun_community_protocol::ids::{CommunityId, MemberId};
use zaun_community_protocol::permissions::Role;
use zaun_community_protocol::permissions::invites::redeemable_roles;

use super::chan::floor_of;
use super::{Actor, ChannelView, Ctx, ServiceError};
use crate::repo::invites::{self, InviteRecord};
use crate::repo::{counters, member_roles, roles};

/// Default roles the issuer could still assign now (permissions §4.7); the rest are dropped.
pub(super) fn apply_default_roles(
    ctx: &Ctx<'_>,
    c: CommunityId,
    m: MemberId,
    invite: &InviteRecord,
) -> Result<(), ServiceError> {
    let ids = invites::roles(ctx.tx, c, invite.invite_id)?;
    if ids.is_empty() {
        return Ok(());
    }
    let Some(issuer) = Actor::load(ctx.tx, c, invite.created_by, ctx.now_ms)? else {
        return Ok(());
    };
    let mut held = Vec::new();
    for id in ids {
        if let Some(r) = roles::get(ctx.tx, c, id)? {
            held.push(Role {
                id,
                permissions: r.permissions,
                position: u32::try_from(r.position).unwrap_or(0),
            });
        }
    }
    let resolver = issuer.resolver(ctx.now_ms);
    let (party, cp) = (resolver.party(), resolver.community().effective);
    for role in redeemable_roles(&party, cp, &held) {
        member_roles::add(ctx.tx, c, m, role)?;
    }
    Ok(())
}

/// The new member's starting cursors: its member-stream head and, per visible channel, its
/// floor (nothing below it is readable, §10.6).
pub(super) fn cursors(ctx: &Ctx<'_>, c: CommunityId, m: MemberId) -> Result<Cursors, ServiceError> {
    let member = counters::member(ctx.tx, c, m)?.head;
    let mut channels = Vec::new();
    if let Some(actor) = Actor::load(ctx.tx, c, m, ctx.now_ms)? {
        for view in ChannelView::all(ctx.tx, c)? {
            if view.visible_to(&actor, ctx.now_ms) {
                let seq = floor_of(ctx.tx, &actor, view.id())?;
                channels.push(ChannelCursor {
                    channel_id: view.id(),
                    seq,
                });
            }
        }
    }
    Ok(Cursors { member, channels })
}
