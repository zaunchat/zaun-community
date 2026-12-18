//! `community.leave` (specification §8.1, §6.1), and how long an ended binding's connection
//! is kept.

use zaun_community_protocol::event::{MemberLeft, MembershipUpdated};
use zaun_community_protocol::model::MembershipState;

use crate::prelude::*;
use crate::repo::connections;
use crate::repo::members::state as member_state;
use crate::service::resolve_audience;

/// Grace period before a connection whose binding ended is deleted (§6.1: at least 60 s).
pub const END_GRACE_MS: u64 = 60_000;

/// How long the connection of a member removed (kicked, banned, rejected, expired) waits for
/// its client's next hello, which hears `member.removed` again (§6.1), before it is deleted.
pub const REMOVED_KEEP_MS: u64 = 7 * 24 * 3_600_000;

/// `community.leave`: the member moves to `left`, its binding ends in the same transaction
/// (§6.1) and the others get `member.left` (live). The owner cannot leave.
///
/// # Errors
/// `CONFLICT{owner_cannot_leave}`, `INTERNAL`.
pub fn leave(ctx: &mut Ctx<'_>) -> Handled {
    let actor = ctx.actor()?;
    if actor.is_owner {
        return Err(ErrorBody::conflict(Reason::OwnerCannotLeave).into());
    }
    let (c, m) = (actor.community, actor.id());
    let pending = actor.state() == MembershipState::Pending;
    member_state::leave(ctx.tx, c, m, ctx.now_ms)?;
    crate::service::dm_requests::member_gone(ctx.tx, c, m, ctx.now_ms)?;
    connections::end_member(ctx.tx, c, m, ctx.now_ms.saturating_add(END_GRACE_MS))?;
    ctx.changes.end_binding = true;
    if pending {
        // SPEC: a pending member is visible only to approvers (§8.9), so withdrawing a
        // request tells only them, with `membership.updated`, never `member.left` to all.
        let approvers = resolve_audience(
            ctx.tx,
            c,
            &Audience::Permission(Permissions::APPROVE_MEMBERS),
            ctx.now_ms,
        )?;
        let updated = MembershipUpdated {
            member_id: m,
            state: MembershipState::Left,
            until: None,
        };
        ctx.emit_member(
            &Audience::Members(approvers),
            &Event::MembershipUpdated(updated),
        )?;
        return ok(&Empty {});
    }
    ctx.emit_live(
        Audience::Admitted { except: Some(m) },
        &Event::MemberLeft(MemberLeft { member_id: m }),
    )?;
    // The groups of encrypted channels the member held keys for must remove it (§8.18).
    let groups = crate::repo::e2ee::groups_of(ctx.tx, c, m)?;
    crate::service::e2ee::announce_channels(ctx, c, groups)?;
    ok(&Empty {})
}
