//! `invite.create` (specification §8.6, permissions §4.7). Redemption is in
//! [`crate::service::invites::redeem`].

use serde_json::json;
use zaun_community_protocol::command::invite::{Create, Created};
use zaun_community_protocol::command::object::{InviteCreation as Wire, InviteLink};
use zaun_community_protocol::ids::{InviteId, InviteSecret};
use zaun_community_protocol::permissions::Role;
use zaun_community_protocol::permissions::invites::{InviteCreation, InviteRequest, invite_create};

use crate::prelude::*;
use crate::repo::invites::InviteRecord;
use crate::repo::{invites, roles};
use crate::service::invites::link::{derive_secret, link, secret_hash, stricter};
use crate::service::roles::grants::Grants;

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
    crate::service::bots::shared::unmanaged(ctx, &role_ids)?;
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
    // Never the link: it admits whoever holds it.
    ctx.emit_member(
        &Audience::Permission(Permissions::MANAGE_INVITES),
        &Event::InviteCreated(zaun_community_protocol::event::InviteCreated {
            invite_id,
            channel_id: channel,
            max_uses: rec.max_uses,
            expires_at,
        }),
    )?;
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
