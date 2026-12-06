//! `moderation.lockdown.get`, `.enable` and `.disable` (specification §8.10, permissions
//! §4.6, governance §9).

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::lockdown::{Enable, GetResponse};
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::ids::LockdownId;
use zaun_community_protocol::permissions::{ActiveLockdown, Lockdown, LockdownRestrictions as L};
use zaun_community_protocol::permissions::{Top, safety};

use crate::repo::admission;
use crate::repo::moderation::lockdown_expiry as mod_lockdown_ops;
use crate::repo::moderation::lockdowns::{self as mod_lockdowns, LockdownRow};
use crate::service::moderation::lock_expire::end_if_due;
use crate::service::moderation::lock_map::{flags, wire};
use crate::service::moderation::lock_view::{announce, full, view_for};
use crate::service::{Ctx, Handled, ok};

/// `restrict_newcomers` window when the body gives none: one day.
// SPEC: §8.10 makes `newcomer_window_s` optional without a default.
const DEFAULT_NEWCOMER_WINDOW_S: u64 = 86_400;

/// `moderation.lockdown.get`: `{lockdown}`, the full form for `MANAGE_SAFETY` holders, the
/// public form otherwise, `null` when none is active.
///
/// # Errors
/// `INTERNAL`.
pub(super) fn get(ctx: &mut Ctx<'_>) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    end_if_due(ctx.tx, c, ctx.now_ms)?;
    let row = mod_lockdowns::open(ctx.tx, c)?;
    let actor = ctx.actor()?;
    ok(&GetResponse {
        lockdown: row.map(|r| view_for(&r, actor, ctx.now_ms)),
    })
}

/// The active lockdown as management sees it, with the policy's current newcomer mask.
fn active(row: &LockdownRow, newcomers: Permissions) -> ActiveLockdown {
    ActiveLockdown {
        enabled_by: row.actor_top.map_or(Top::Owner, Top::Position),
        mask: Lockdown::max_mask(row.flags, newcomers),
    }
}

/// `moderation.lockdown.enable`: starts a lockdown, replacing the active one (which needs the
/// `.disable` checks for it as well).
///
/// # Errors
/// `FORBIDDEN` (`MANAGE_SAFETY`, hierarchy, bits not held before the lockdown step),
/// `TIMED_OUT`, `INTERNAL`.
pub(super) fn enable(ctx: &mut Ctx<'_>, body: &Enable) -> Handled {
    let cp = ctx.require(None, false, Permissions::empty())?;
    let (c, now, party) = (ctx.community()?, ctx.now_ms, ctx.party()?);
    let me = ctx.actor()?.id();
    end_if_due(ctx.tx, c, now)?;
    let newcomers =
        admission::get(ctx.tx, c)?.map_or(Permissions::empty(), |p| p.newcomer_restrictions);
    let current = mod_lockdowns::open(ctx.tx, c)?;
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
        mod_lockdown_ops::end(ctx.tx, c, old.id, now, Some(me))?;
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
    mod_lockdowns::insert(ctx.tx, c, &row)?;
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

/// `moderation.lockdown.disable`: ends the active lockdown; `top(A) ≥` its enabler's
/// recorded top (owner exempt).
// SPEC: §8.10 does not say what disabling with no active lockdown answers; it is a no-op `{}`
// (after the permission check), with no event and no audit entry.
///
/// # Errors
/// `FORBIDDEN` (`MANAGE_SAFETY`, hierarchy), `TIMED_OUT`, `INTERNAL`.
pub(super) fn disable(ctx: &mut Ctx<'_>) -> Handled {
    let cp = ctx.require(None, false, Permissions::empty())?;
    let (c, now, party) = (ctx.community()?, ctx.now_ms, ctx.party()?);
    let me = ctx.actor()?.id();
    end_if_due(ctx.tx, c, now)?;
    let Some(row) = mod_lockdowns::open(ctx.tx, c)? else {
        return ok(&Empty {});
    };
    let newcomers =
        admission::get(ctx.tx, c)?.map_or(Permissions::empty(), |p| p.newcomer_restrictions);
    safety::lockdown_disable(&party, cp.before_lockdown, active(&row, newcomers))
        .map_err(|r| ctx.refuse(&r))?;
    mod_lockdown_ops::end(ctx.tx, c, row.id, now, Some(me))?;
    let changes = json!({ "restrictions": [wire(row.flags), null] });
    let target = ("lockdown", Some(row.id.as_bytes().to_vec()));
    ctx.audit("lockdown.disable", target, None, None, &changes)?;
    announce(ctx.tx, c, now, Some(me), None)?;
    ok(&Empty {})
}
