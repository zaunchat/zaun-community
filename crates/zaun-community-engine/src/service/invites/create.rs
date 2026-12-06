//! `invite.create`, `invite.list`, `invite.revoke` (specification §8.6, permissions §4.7).
//! Redemption is in `invite_redeem.rs`.

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::invite::{Create, Created, List, Page, Revoke};
use zaun_community_protocol::command::object::{
    Empty, InviteCreation as Wire, InviteLink, InviteSummary,
};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::ids::{InviteId, InviteSecret};
use zaun_community_protocol::permissions::Role;
use zaun_community_protocol::permissions::invites::{InviteCreation, InviteRequest, invite_create};

use crate::repo::invites::{self, InviteRecord};
use crate::repo::roles;
use crate::service::invites::link::{derive_secret, link, secret_hash, stricter};
use crate::service::roles::grants::Grants;
use crate::service::{Ctx, Handled, ok};

/// `invite.create`.
///
/// # Errors
/// `FORBIDDEN`, `NOT_FOUND`, `BAD_REQUEST`, `INTERNAL`.
pub fn create(ctx: &mut Ctx<'_>, body: &Create) -> Handled {
    let channel = body.channel_id.or(ctx.envelope.channel_id);
    let view = channel.map(|ch| ctx.visible_channel(ch)).transpose()?;
    let pre_approved = body.pre_approved.unwrap_or(false);
    let cond = if pre_approved {
        Permissions::APPROVE_MEMBERS
    } else {
        Permissions::empty()
    };
    ctx.require(view.as_ref(), false, cond)?;
    let actor = ctx.actor()?.clone();
    let c = actor.community;
    let policy = crate::service::membership::admission_policy(ctx.tx, c)?;
    let role_ids = body.default_role_ids.clone().unwrap_or_default();
    // A bot's managed role is assigned only with its bot (permissions §2.1).
    crate::service::bots::unmanaged(ctx, &role_ids)?;
    let mut default_roles = Vec::new();
    for id in &role_ids {
        let r = roles::get(ctx.tx, c, *id)?.ok_or_else(ErrorBody::not_found)?;
        default_roles.push(Role {
            id: *id,
            permissions: r.permissions,
            position: u32::try_from(r.position).unwrap_or(0),
        });
    }
    // F2: each default role's channel overrides must be held by the issuer too.
    let grants = Grants::load(ctx.tx, c, &actor, default_roles, ctx.now_ms)?;
    let default_roles = grants.list();
    // An override that requires approval makes the invitation require it (§8.6); with
    // `pre_approved` that is the same conflict as `requires_approval: true`.
    let requires_approval = body.requires_approval.unwrap_or(false)
        || body
            .admission_overrides
            .is_some_and(|o| o.requires_approval == Some(true));
    let request = InviteRequest {
        rule: match policy.invite_creation {
            Wire::Permission => InviteCreation::Permission,
            Wire::Active => InviteCreation::Active,
            Wire::Moderators => InviteCreation::Moderators,
        },
        default_roles: &default_roles,
        requires_approval,
        pre_approved,
        overrides_stricter: body
            .admission_overrides
            .as_ref()
            .is_none_or(|o| stricter(&policy, o)),
    };
    let cp = ctx.cp()?.effective;
    invite_create(&actor.party(ctx.now_ms), actor.state(), cp, &request)
        .map_err(|r| ctx.refuse(&r))?;
    let invite_id = ctx.new_id(InviteId::random)?;
    // A bound command always has a `request_id`; without one nothing can be replayed.
    let secret = match ctx.envelope.request_id {
        Some(request) => derive_secret(&ctx.host.secret, c, invite_id, request),
        None => ctx.new_id(InviteSecret::random)?,
    };
    let expires_at = body
        .expires_in_s
        .map(|s| ctx.now_ms.saturating_add(s.saturating_mul(1000)));
    let rec = InviteRecord {
        invite_id,
        secret_hash: secret_hash(&secret),
        created_by: actor.id(),
        channel_id: channel,
        max_uses: (body.max_uses > 0).then_some(body.max_uses),
        uses: 0,
        expires_at,
        revoked_at: None,
        requires_approval,
        pre_approved,
        sponsored: body.sponsored.unwrap_or(false),
        admission_overrides: serde_json::to_string(&body.admission_overrides.unwrap_or_default())?,
        created_at: ctx.now_ms,
    };
    invites::insert(ctx.tx, c, &rec, &role_ids)?;
    let link = link(ctx, c, &secret, expires_at)?;
    ctx.audit(
        "invite.create",
        ("invite", Some(invite_id.as_bytes().to_vec())),
        channel,
        None,
        &json!({}),
    )?;
    ok(&Created {
        invite_id,
        link: InviteLink::new(link),
        expires_at,
        max_uses: body.max_uses,
    })
}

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

/// `invite.revoke`: the creator, or `MANAGE_INVITES`. Revoking twice is a no-op.
///
/// # Errors
/// `NOT_FOUND`, `FORBIDDEN`, `INTERNAL`.
pub fn revoke(ctx: &mut Ctx<'_>, body: &Revoke) -> Handled {
    let actor = ctx.actor()?.clone();
    let rec =
        invites::get(ctx.tx, actor.community, body.invite_id)?.ok_or_else(ErrorBody::not_found)?;
    ctx.require(None, rec.created_by != actor.id(), Permissions::empty())?;
    invites::revoke(ctx.tx, actor.community, body.invite_id, ctx.now_ms)?;
    ctx.audit(
        "invite.revoke",
        ("invite", Some(body.invite_id.as_bytes().to_vec())),
        rec.channel_id,
        None,
        &json!({}),
    )?;
    ok(&Empty {})
}
