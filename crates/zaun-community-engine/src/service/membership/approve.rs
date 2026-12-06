//! `membership.approve` and `membership.reject` (specification §8.9; `schema.md` "Approval
//! is one transaction").

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::membership::{Approve, Reject};
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::event::{Event, MemberRemoved, RemovalReason};
use zaun_community_protocol::ids::{CommunityId, InviteId};
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::{ConflictReason, Refusal, Role, members};

use crate::repo::{admission, connections, invites, members::roles as member_roles, rejections};
use crate::service::channels::view::grant_floors;
use crate::service::invites::join::redeemable_defaults;
use crate::service::membership::{queue as mbr_queue, transitions as mbr_sql, view as mbr_view};
use crate::service::roles::grants::Grants;
use crate::service::{
    Actor, Audience, Ctx, Handled, REMOVED_KEEP_MS, ServiceError, common::views, event_envelope, ok,
};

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
    // F2: the approver must hold each default role's channel overrides too.
    let grants = Grants::load(ctx.tx, c, ctx.actor()?, defaults, now)?;
    members::approve(&party, cp, &subject.party(now), state, &grants.list())
        .map_err(|r| ctx.refuse(&r))?;
    let defaults = grants.roles();
    let m = body.member_id;
    let new_state = if state == S::Pending {
        let probation = probation_ms(ctx, c, &subject)?;
        let skip = body.skip_probation == Some(true) || probation == 0;
        let new = if skip { S::Active } else { S::Probation };
        let until = (new == S::Probation).then(|| now.saturating_add(probation));
        mbr_sql::admit(ctx.tx, c, m, new, until, party.id, now)?;
        for role in defaults {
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
/// member key is not banned, but cannot request membership or redeem an invitation here
/// until `cooldown_s` (default one day) has passed (S9). After commit the subject's connection gets `member.removed`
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
    // S9: the key cannot apply again before the cooldown ends.
    rejections::set(ctx.tx, c, m, now.saturating_add(body.cooldown_ms()))?;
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

/// The probation period for a member leaving `pending`: the policy's, or the stricter one its
/// invitation set, kept with the member at redemption (§8.6).
fn probation_ms(ctx: &Ctx<'_>, c: CommunityId, subject: &Actor) -> Result<u64, ServiceError> {
    let policy = admission::get(ctx.tx, c)?
        .ok_or_else(|| ServiceError::Internal("no admission policy".into()))?;
    let secs = subject
        .member
        .admission
        .probation_s(policy.probation_period_s);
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
    redeemable_defaults(ctx, c, &invite)
}
