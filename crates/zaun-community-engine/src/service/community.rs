//! Community commands besides creation (specification §8.1).

use zaun_community_protocol::command::community::Info;
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::event::{Event, MemberLeft};

use super::{Audience, Ctx, Handled, ok, views};
use crate::repo::{communities, connections, member_state};

/// Grace period before a connection whose binding ended is deleted (§6.1: at least 60 s).
pub const END_GRACE_MS: u64 = 60_000;
/// How long the connection of a member removed (kicked, banned, rejected, expired) waits for
/// its client's next hello, which hears `member.removed` again (§6.1), before it is deleted.
pub const REMOVED_KEEP_MS: u64 = 7 * 24 * 3_600_000;

/// `community.get`: the signed descriptor and delegation, the profile and the owner.
///
/// # Errors
/// `NOT_FOUND` if the community row vanished, `INTERNAL`.
pub fn get(ctx: &mut Ctx<'_>) -> Handled {
    let c = ctx.community()?;
    let rec = communities::get(ctx.tx, c)?.ok_or_else(ErrorBody::not_found)?;
    let owner_id = rec.owner_member_id.ok_or_else(ErrorBody::not_found)?;
    let (descriptor, delegation) = views::signed_pair(&rec);
    ok(&Info {
        descriptor,
        delegation,
        profile: views::profile(&rec),
        owner_id,
    })
}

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
    member_state::leave(ctx.tx, c, m, ctx.now_ms)?;
    connections::end_member(ctx.tx, c, m, ctx.now_ms.saturating_add(END_GRACE_MS))?;
    ctx.changes.end_binding = true;
    ctx.emit_live(
        Audience::Admitted { except: Some(m) },
        &Event::MemberLeft(MemberLeft { member_id: m }),
    )?;
    ok(&Empty {})
}
