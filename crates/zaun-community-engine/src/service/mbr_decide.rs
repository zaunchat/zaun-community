//! `membership.approve` and `membership.reject` (specification §8.9; `schema.md` "Approval
//! is one transaction").

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::membership::{Approve, Reject};
use zaun_community_protocol::command::object::{AdmissionOverrides, Empty};
use zaun_community_protocol::event::{Event, MemberRemoved, RemovalReason};
use zaun_community_protocol::ids::{CommunityId, InviteId};
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::invites::redeemable_roles;
use zaun_community_protocol::permissions::{ConflictReason, Refusal, Role, members};

use super::super::chan::grant_floors;
use super::super::{
    Actor, Audience, Ctx, Handled, REMOVED_KEEP_MS, ServiceError, event_envelope, ok, views,
};
use super::{mbr_queue, mbr_sql, mbr_view};
use crate::repo::{admission, connections, invites, member_roles, roles};

/// Approves a `pending` member (→ `probation`, or `active` with `skip_probation` or no
/// probation period) or ends a `probation` early (→ `active`).
///
/// # Errors
/// `FORBIDDEN`, `NOT_FOUND`, `CONFLICT` (wrong state or expired request), `INTERNAL`.
pub fn approve(ctx: &mut Ctx<'_>, body: &Approve) -> Handled {
    ctx.require(None, true, Permissions::empty())?;
    let (c, now) = (ctx.community()?, ctx.now_ms);
    let subject = mbr_view::target(ctx, body.member_id)?;
    let state = subject.state();
    let request = mbr_queue::request_of(ctx.tx, c, body.member_id)?;
    let defaults = match (state, request) {
        (S::Pending, Some((via, _, expires))) if expires > now => default_roles(ctx, c, via)?,
        (S::Pending, _) => {
            return Err(ctx.refuse(&Refusal::Conflict(ConflictReason::WrongState)));
        }
        _ => Vec::new(),
    };
    let party = ctx.party()?;
    let cp = ctx.cp()?.effective;
    members::approve(&party, cp, &subject.party(now), state, &defaults)
        .map_err(|r| ctx.refuse(&r))?;
    let m = body.member_id;
    let new_state = if state == S::Pending {
        let probation = probation_ms(ctx, c, &subject)?;
        let skip = body.skip_probation == Some(true) || probation == 0;
        let new = if skip { S::Active } else { S::Probation };
        let until = (new == S::Probation).then(|| now.saturating_add(probation));
        mbr_sql::admit(ctx.tx, c, m, new, until, party.id, now)?;
        for role in &defaults {
            member_roles::add(ctx.tx, c, m, role.id)?;
        }
        new
    } else {
        mbr_sql::promote(ctx.tx, c, m)?;
        S::Active
    };
    let after = Actor::load(ctx.tx, c, m, now)?
        .ok_or_else(|| ServiceError::Internal("member vanished".into()))?;
    if state == S::Pending {
        // SPEC: §9.3 lists overrides, role permissions, role assignment and channel moves
        // as visibility changes, not membership states; the approved member gets floors
        // here and learns its channels from `membership.updated` + `sync.snapshot`, with no
        // `channel.created{access_gained}` (suspend and restore likewise).
        grant_floors(ctx.tx, &after, now)?;
        let object = views::member(ctx.tx, c, &after.member, false)?;
        ctx.emit_live(
            Audience::Admitted { except: Some(m) },
            &Event::MemberJoined(object),
        )?;
    }
    mbr_view::emit_updated(ctx, m, new_state, None)?;
    let change = json!({ "state": [state, new_state] });
    ctx.audit(
        "membership.approve",
        ("member", Some(m.as_bytes().to_vec())),
        None,
        None,
        &change,
    )?;
    ok(&mbr_view::moderated(ctx.tx, c, &after.member)?)
}

/// Rejects a `pending` member: it moves to `left` (`rejected`), its binding ends (§6.1); the
/// member key is not banned. After commit the subject's connection gets `member.removed`
/// and closes.
///
/// # Errors
/// `FORBIDDEN`, `NOT_FOUND`, `CONFLICT`, `INTERNAL`.
pub fn reject(ctx: &mut Ctx<'_>, body: &Reject) -> Handled {
    ctx.require(None, true, Permissions::empty())?;
    let (c, now, m) = (ctx.community()?, ctx.now_ms, body.member_id);
    let subject = mbr_view::target(ctx, m)?;
    members::reject(subject.state()).map_err(|r| ctx.refuse(&r))?;
    mbr_sql::reject(ctx.tx, c, m, now)?;
    let reason = RemovalReason::Rejected;
    let keep = now.saturating_add(REMOVED_KEEP_MS);
    connections::end_removed(ctx.tx, c, m, &serde_json::to_string(&reason)?, keep)?;
    let removed = Event::MemberRemoved(MemberRemoved { reason });
    let actor = Some(ctx.actor()?.id());
    let text = event_envelope(&removed, c, None, "live", now, actor)?;
    ctx.changes.removed.push((c, m, reason, vec![text]));
    mbr_view::emit_updated(ctx, m, S::Left, None)?;
    let change = json!({ "state": [S::Pending, S::Left] });
    let target = ("member", Some(m.as_bytes().to_vec()));
    ctx.audit(
        "membership.reject",
        target,
        None,
        body.reason.clone(),
        &change,
    )?;
    ok(&Empty {})
}

/// The probation period for a member leaving `pending`: the policy's, or the invitation's
/// stricter override (§8.6).
fn probation_ms(ctx: &Ctx<'_>, c: CommunityId, subject: &Actor) -> Result<u64, ServiceError> {
    let policy = admission::get(ctx.tx, c)?
        .ok_or_else(|| ServiceError::Internal("no admission policy".into()))?;
    let mut secs = policy.probation_period_s;
    if let Some(id) = subject.member.invited_by_invite
        && let Some(inv) = invites::get(ctx.tx, c, id)?
        && let Ok(o) = serde_json::from_str::<AdmissionOverrides>(&inv.admission_overrides)
    {
        secs = secs.max(o.probation_period_s.unwrap_or(0));
    }
    Ok(secs.saturating_mul(1000))
}

/// The invitation's default roles its issuer could still assign (permissions §4.7); they are
/// applied when the member leaves `pending` (§8.6).
fn default_roles(
    ctx: &Ctx<'_>,
    c: CommunityId,
    via: Option<InviteId>,
) -> Result<Vec<Role>, ServiceError> {
    let Some(invite) = via.and_then(|i| invites::get(ctx.tx, c, i).ok().flatten()) else {
        return Ok(Vec::new());
    };
    let mut held = Vec::new();
    for id in invites::roles(ctx.tx, c, invite.invite_id)? {
        if let Some(r) = roles::get(ctx.tx, c, id)? {
            let position = u32::try_from(r.position).unwrap_or(0);
            held.push(Role {
                id,
                permissions: r.permissions,
                position,
            });
        }
    }
    let Some(issuer) = Actor::load(ctx.tx, c, invite.created_by, ctx.now_ms)? else {
        return Ok(Vec::new());
    };
    let resolver = issuer.resolver(ctx.now_ms);
    let (party, cp) = (resolver.party(), resolver.community().effective);
    let keep: Vec<_> = redeemable_roles(&party, cp, &held).collect();
    Ok(held.into_iter().filter(|r| keep.contains(&r.id)).collect())
}
