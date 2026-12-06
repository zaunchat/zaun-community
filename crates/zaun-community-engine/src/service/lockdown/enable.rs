//! `moderation.lockdown.enable` (specification §8.10, permissions §4.6).

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::lockdown::Enable;
use zaun_community_protocol::ids::LockdownId;
use zaun_community_protocol::permissions::{LockdownRestrictions as L, Top, safety};

use crate::repo::admission;
use crate::repo::moderation::lockdowns::LockdownRow;
use crate::repo::moderation::{lockdown_expiry, lockdowns};
use crate::service::lockdown::expire::end_if_due;
use crate::service::lockdown::get::active;
use crate::service::lockdown::restrictions::{flags, wire};
use crate::service::lockdown::view::{announce, full};
use crate::service::{Ctx, Handled, ok};

/// `restrict_newcomers` window when the body gives none: one day.
// SPEC: §8.10 makes `newcomer_window_s` optional without a default.
const DEFAULT_NEWCOMER_WINDOW_S: u64 = 86_400;

/// `moderation.lockdown.enable`: starts a lockdown, replacing the active one (which needs the
/// `.disable` checks for it as well).
///
/// # Errors
/// `FORBIDDEN` (`MANAGE_SAFETY`, hierarchy, bits not held before the lockdown step),
/// `TIMED_OUT`, `INTERNAL`.
pub(crate) fn enable(ctx: &mut Ctx<'_>, body: &Enable) -> Handled {
    let cp = ctx.require(None, false, Permissions::empty())?;
    let (c, now, party) = (ctx.community()?, ctx.now_ms, ctx.party()?);
    let me = ctx.actor()?.id();
    end_if_due(ctx.tx, c, now)?;
    let newcomers =
        admission::get(ctx.tx, c)?.map_or(Permissions::empty(), |p| p.newcomer_restrictions);
    let current = lockdowns::open(ctx.tx, c)?;
    let restrictions = flags(&body.restrictions);
    let expires_in_ms = body.expires_in_s.saturating_mul(1000);
    safety::lockdown_enable(
        &party,
        cp.before_lockdown,
        restrictions,
        newcomers,
        expires_in_ms,
        current.as_ref().map(|r| active(r, newcomers)),
    )
    .map_err(|r| ctx.refuse(&r))?;
    if let Some(old) = &current {
        lockdown_expiry::end(ctx.tx, c, old.id, now, Some(me))?;
    }
    let row = LockdownRow {
        id: ctx.new_id(LockdownId::random)?,
        flags: restrictions,
        newcomer_window_s: if restrictions.contains(L::RESTRICT_NEWCOMERS) {
            body.newcomer_window_s.unwrap_or(DEFAULT_NEWCOMER_WINDOW_S)
        } else {
            0
        },
        forced_slowmode_s: body.forced_slowmode_s.unwrap_or(0),
        actor: me,
        actor_top: match party.top {
            Top::Owner => None,
            Top::Position(p) => Some(p),
        },
        reason: body.reason.clone(),
        created_at: now,
        expires_at: now.saturating_add(expires_in_ms),
    };
    lockdowns::insert(ctx.tx, c, &row)?;
    let (action, old_wire, old_exp) = match &current {
        Some(o) => ("lockdown.update", json!(wire(o.flags)), json!(o.expires_at)),
        None => ("lockdown.enable", json!(null), json!(null)),
    };
    let changes = json!({
        "restrictions": [old_wire, wire(row.flags)],
        "expires_at": [old_exp, row.expires_at],
    });
    let target = ("lockdown", Some(row.id.as_bytes().to_vec()));
    ctx.audit(action, target, None, body.reason.clone(), &changes)?;
    announce(ctx.tx, c, now, Some(me), Some(&row))?;
    ok(&full(&row))
}
