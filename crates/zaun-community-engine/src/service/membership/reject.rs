//! `membership.reject` (specification §8.9).

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::membership::Reject;
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::event::{Event, MemberRemoved, RemovalReason};
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::members;

use crate::repo::{connections, rejections};
use crate::service::membership::{transitions, view};
use crate::service::{Ctx, Handled, REMOVED_KEEP_MS, event_envelope, ok};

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
    let subject = view::target(ctx, m)?;
    members::reject(subject.state()).map_err(|r| ctx.refuse(&r))?;
    transitions::reject(ctx.tx, c, m, now)?;
    // S9: the key cannot apply again before the cooldown ends.
    rejections::set(ctx.tx, c, m, now.saturating_add(body.cooldown_ms()))?;
    let reason = RemovalReason::Rejected;
    let keep = now.saturating_add(REMOVED_KEEP_MS);
    connections::end_removed(ctx.tx, c, m, &serde_json::to_string(&reason)?, keep)?;
    let removed = Event::MemberRemoved(MemberRemoved { reason });
    let actor = Some(ctx.actor()?.id());
    let text = event_envelope(&removed, c, None, "live", now, actor)?;
    ctx.changes.removed.push((c, m, reason, vec![text]));
    view::emit_updated(ctx, m, S::Left, None)?;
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
