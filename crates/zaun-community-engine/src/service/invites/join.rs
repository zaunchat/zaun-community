//! Helpers of `invite.redeem`: default roles and starting cursors.

use zaun_community_protocol::command::object::{ChannelCursor, Cursors};
use zaun_community_protocol::ids::{CommunityId, MemberId};
use zaun_community_protocol::permissions::Role;
use zaun_community_protocol::permissions::invites::redeemable_roles;

use crate::repo::invites::InviteRecord;
use crate::repo::members::roles as member_roles;
use crate::repo::{counters, invites, roles};
use crate::service::channels::view::floor_of;
use crate::service::roles::grants::Grants;
use crate::service::{Actor, ChannelView, Ctx, ServiceError};

/// Default roles the issuer could still assign now (permissions §4.7); the rest are dropped.
pub(crate) fn apply_default_roles(
    ctx: &Ctx<'_>,
    c: CommunityId,
    m: MemberId,
    invite: &InviteRecord,
) -> Result<(), ServiceError> {
    for role in redeemable_defaults(ctx, c, invite)? {
        member_roles::add(ctx.tx, c, m, role.id)?;
    }
    Ok(())
}

/// The invitation's default roles that still exist, are not a bot's managed role
/// (permissions §2.1) and that its issuer could still assign now (§4.7), checked when a
/// member is admitted through it (redemption or approval).
pub(crate) fn redeemable_defaults(
    ctx: &Ctx<'_>,
    c: CommunityId,
    invite: &InviteRecord,
) -> Result<Vec<Role>, ServiceError> {
    let ids = invites::roles(ctx.tx, c, invite.invite_id)?;
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let Some(issuer) = Actor::load(ctx.tx, c, invite.created_by, ctx.now_ms)? else {
        return Ok(Vec::new());
    };
    let mut held = Vec::new();
    for id in ids {
        if let Some(r) = roles::get(ctx.tx, c, id)?.filter(|r| r.managed_by.is_none()) {
            held.push(Role {
                id,
                permissions: r.permissions,
                position: u32::try_from(r.position).unwrap_or(0),
            });
        }
    }
    let resolver = issuer.resolver(ctx.now_ms);
    let (party, cp) = (resolver.party(), resolver.community().effective);
    // F2: the issuer's permissions now in every channel where a role has an override.
    let grants = Grants::load(ctx.tx, c, &issuer, held, ctx.now_ms)?;
    let keep: Vec<_> = redeemable_roles(&party, cp, &grants.list()).collect();
    let roles = grants.roles().iter().filter(|r| keep.contains(&r.id));
    Ok(roles.copied().collect())
}

/// The new member's starting cursors: its member-stream head and, per visible channel, its
/// floor (nothing below it is readable, §10.6).
pub(crate) fn cursors(ctx: &Ctx<'_>, c: CommunityId, m: MemberId) -> Result<Cursors, ServiceError> {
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
