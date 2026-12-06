//! `admission.policy.get` and `admission.policy.update` (specification §8.9).

use serde_json::{Value, json};
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::membership::{PolicyResponse, PolicyUpdate, PolicyUpdated};
use zaun_community_protocol::command::object::{AdmissionPolicy, PolicyLevel, PolicyView};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::event::Event;
use zaun_community_protocol::json::Patch;
use zaun_community_protocol::permissions::safety;

use crate::service::membership::admission as mbr_store;
use crate::service::membership::transitions::int;
use crate::service::{Audience, Ctx, Handled, ServiceError, ok, resolve_audience};

/// The full policy for `MANAGE_SAFETY` holders, otherwise the public summary (any bound
/// member, `pending` included).
///
/// # Errors
/// `INTERNAL`.
pub fn get(ctx: &mut Ctx<'_>) -> Handled {
    let c = ctx.community()?;
    let policy = mbr_store::load(ctx.tx, c)?;
    let full = ctx.cp()?.has(Permissions::MANAGE_SAFETY);
    let open = mbr_store::open(ctx.tx, c)?;
    ok(&if full {
        PolicyResponse {
            policy: Some(policy),
            summary: None,
        }
    } else {
        PolicyResponse {
            policy: None,
            summary: Some(mbr_store::summary(&policy, open)),
        }
    })
}

/// Applies the named fields: a `level` fills the others from its preset, then explicit
/// fields override; a result that differs from the named preset is `custom`. Changes apply to
/// future admissions and to current probation timers.
///
/// # Errors
/// `FORBIDDEN` (permission, or newcomer bits the actor does not hold), `BAD_REQUEST`,
/// `INTERNAL`.
pub fn update(ctx: &mut Ctx<'_>, body: &PolicyUpdate) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let (c, now) = (ctx.community()?, ctx.now_ms);
    let old = mbr_store::load(ctx.tx, c)?;
    let new = merge(&old, body)?;
    let cp = ctx.cp()?.effective;
    safety::admission_policy_update(
        &ctx.party()?,
        cp,
        old.newcomer_restrictions,
        new.newcomer_restrictions,
    )
    .map_err(|r| ctx.refuse(&r))?;
    let by = ctx.actor()?.id();
    mbr_store::save(ctx.tx, c, &new, by, now)?;
    ctx.tx.execute(
        "UPDATE members SET probation_until = COALESCE(approved_at, joined_at) + \
         max(?2, coalesce(admission_probation_s, 0) * 1000) \
         WHERE community_id = ?1 AND state = 'probation'",
        rusqlite::params![
            c.as_bytes(),
            int(new.probation_period_s.saturating_mul(1000))?
        ],
    )?;
    emit(ctx, &new)?;
    let changes = diff(&old, &new)?;
    ctx.audit(
        "admission.policy_update",
        ("community", None),
        None,
        None,
        &changes,
    )?;
    ok(&PolicyUpdated { policy: new })
}

fn set<T: Clone>(field: &Patch<T>, into: &mut T) {
    if let Patch::Set(v) = field {
        *into = v.clone();
    }
}

fn merge(old: &AdmissionPolicy, b: &PolicyUpdate) -> Result<AdmissionPolicy, ServiceError> {
    let level = match &b.level {
        Patch::Set(l) => *l,
        _ => old.level,
    };
    let mut p = match (&b.level, mbr_store::preset(level)) {
        (Patch::Set(_), Some(preset)) => preset,
        _ => old.clone(),
    };
    p.level = level;
    set(&b.requires_approval, &mut p.requires_approval);
    set(&b.waiting_period_s, &mut p.waiting_period_s);
    set(&b.probation_period_s, &mut p.probation_period_s);
    set(&b.probation_activity_min, &mut p.probation_activity_min);
    set(&b.newcomer_restrictions, &mut p.newcomer_restrictions);
    set(&b.join_rate, &mut p.join_rate);
    set(&b.pending_expiry_s, &mut p.pending_expiry_s);
    set(&b.invite_creation, &mut p.invite_creation);
    if p.join_rate.per_hour == 0 {
        return Err(ErrorBody::bad_request(Some("join_rate.per_hour")).into());
    }
    if mbr_store::preset(level).is_some_and(|preset| preset != p) {
        p.level = PolicyLevel::Custom;
    }
    Ok(p)
}

/// `admission.policy.updated`: the full policy to `MANAGE_SAFETY` holders, the public
/// summary to every other bound member (§9.2).
fn emit(ctx: &mut Ctx<'_>, p: &AdmissionPolicy) -> Result<(), ServiceError> {
    let c = ctx.community()?;
    let holders = resolve_audience(
        ctx.tx,
        c,
        &Audience::Permission(Permissions::MANAGE_SAFETY),
        ctx.now_ms,
    )?;
    let others: Vec<_> = resolve_audience(ctx.tx, c, &Audience::Bound, ctx.now_ms)?
        .into_iter()
        .filter(|m| !holders.contains(m))
        .collect();
    let summary = mbr_store::summary(p, mbr_store::open(ctx.tx, c)?);
    ctx.emit_member(
        &Audience::Members(holders),
        &Event::AdmissionPolicyUpdated(PolicyView::Full(p.clone())),
    )?;
    ctx.emit_member(
        &Audience::Members(others),
        &Event::AdmissionPolicyUpdated(PolicyView::Summary(summary)),
    )
}

/// `{"field": [old, new]}` for every changed field.
fn diff(old: &AdmissionPolicy, new: &AdmissionPolicy) -> Result<Value, ServiceError> {
    let (Value::Object(a), Value::Object(b)) =
        (serde_json::to_value(old)?, serde_json::to_value(new)?)
    else {
        return Ok(json!({}));
    };
    let mut out = serde_json::Map::new();
    for (k, v) in &b {
        if a.get(k) != Some(v) {
            out.insert(k.clone(), json!([a.get(k), v]));
        }
    }
    Ok(Value::Object(out))
}
