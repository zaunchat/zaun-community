//! `member.permissions` (specification §8.3).

use zaun_community_protocol::command::member::{MemberPermissions, PermissionsOf};

use crate::prelude::*;
use crate::service::members::view;

/// `member.permissions`: the effective permissions the host checks for a member (absent: the
/// actor), community-wide (`cp`) or in a channel (`chp`: overrides, timeout, waiting period,
/// lockdown). Any member may ask: roles, overrides and members are what members see. The
/// channel must be one the actor can view, the member one `member.get` would show; else
/// `NOT_FOUND`.
// SPEC: the member's view of the channel is not required: a member who cannot view it gets
// its bits without `VIEW_CHANNEL` (permissions §3 step 6 clears the rest).
///
/// # Errors
/// `NOT_FOUND`, `INTERNAL`.
pub fn permissions(ctx: &mut Ctx<'_>, body: &PermissionsOf) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let channel = body
        .channel_id
        .map(|ch| ctx.visible_channel(ch))
        .transpose()?;
    let subject = match body.member_id {
        Some(m) if m != ctx.actor()?.id() => view::target(ctx, m)?,
        _ => ctx.actor()?.clone(),
    };
    let resolver = subject.resolver(ctx.now_ms);
    let resolved = match &channel {
        Some(view) => resolver.channel(&view.input()),
        None => resolver.community(),
    };
    ok(&MemberPermissions {
        permissions: resolved.effective,
    })
}
