//! `moderation.lockdown.disable` (specification §8.10, permissions §4.6).

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::permissions::safety;

use crate::repo::admission;
use crate::repo::moderation::{lockdown_expiry, lockdowns};
use crate::service::lockdown::expire::end_if_due;
use crate::service::lockdown::get::active;
use crate::service::lockdown::restrictions::wire;
use crate::service::lockdown::view::announce;
use crate::service::{Ctx, Handled, ok};

/// `moderation.lockdown.disable`: ends the active lockdown; `top(A) ≥` its enabler's
/// recorded top (owner exempt).
// SPEC: §8.10 does not say what disabling with no active lockdown answers; it is a no-op `{}`
// (after the permission check), with no event and no audit entry.
///
/// # Errors
/// `FORBIDDEN` (`MANAGE_SAFETY`, hierarchy), `TIMED_OUT`, `INTERNAL`.
pub(crate) fn disable(ctx: &mut Ctx<'_>) -> Handled {
    let cp = ctx.require(None, false, Permissions::empty())?;
    let (c, now, party) = (ctx.community()?, ctx.now_ms, ctx.party()?);
    let me = ctx.actor()?.id();
    end_if_due(ctx.tx, c, now)?;
    let Some(row) = lockdowns::open(ctx.tx, c)? else {
        return ok(&Empty {});
    };
    let newcomers =
        admission::get(ctx.tx, c)?.map_or(Permissions::empty(), |p| p.newcomer_restrictions);
    safety::lockdown_disable(&party, cp.before_lockdown, active(&row, newcomers))
        .map_err(|r| ctx.refuse(&r))?;
    lockdown_expiry::end(ctx.tx, c, row.id, now, Some(me))?;
    let changes = json!({ "restrictions": [wire(row.flags), null] });
    let target = ("lockdown", Some(row.id.as_bytes().to_vec()));
    ctx.audit("lockdown.disable", target, None, None, &changes)?;
    announce(ctx.tx, c, now, Some(me), None)?;
    ok(&Empty {})
}
