//! `moderation.lockdown.get` (specification §8.10, permissions §4.6, governance §9), and the
//! active-lockdown object `.enable` shares.

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::lockdown::GetResponse;
use zaun_community_protocol::permissions::{ActiveLockdown, Lockdown, Top};

use crate::repo::moderation::lockdowns;
use crate::repo::moderation::lockdowns::LockdownRow;
use crate::service::lockdown::expire::end_if_due;
use crate::service::lockdown::view::view_for;
use crate::service::{Ctx, Handled, ok};

/// `moderation.lockdown.get`: `{lockdown}`, the full form for `MANAGE_SAFETY` holders, the
/// public form otherwise, `null` when none is active.
///
/// # Errors
/// `INTERNAL`.
pub(crate) fn get(ctx: &mut Ctx<'_>) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    end_if_due(ctx.tx, c, ctx.now_ms)?;
    let row = lockdowns::open(ctx.tx, c)?;
    let actor = ctx.actor()?;
    ok(&GetResponse {
        lockdown: row.map(|r| view_for(&r, actor, ctx.now_ms)),
    })
}

/// The active lockdown as management sees it, with the policy's current newcomer mask.
pub(crate) fn active(row: &LockdownRow, newcomers: Permissions) -> ActiveLockdown {
    ActiveLockdown {
        enabled_by: row.actor_top.map_or(Top::Owner, Top::Position),
        mask: Lockdown::max_mask(row.flags, newcomers),
    }
}
