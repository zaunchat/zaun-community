//! `invite.revoke` (specification §8.6, permissions §4.7).

use serde_json::json;
use zaun_community_protocol::command::invite::Revoke;

use crate::prelude::*;
use crate::repo::invites;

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
