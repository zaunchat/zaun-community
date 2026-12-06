//! `member.kick` and the end of a membership shared with `member.ban` (specification §6.1,
//! §8.3; `schema.md` "A ban is one transaction").

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::member::Kick;
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::envelope::{ErrorBody, ResponseEnvelope};
use zaun_community_protocol::event::{
    Event, MemberLeft, MemberRemoved, MembershipUpdated, RemovalReason,
};
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::members as checks;

use crate::repo::connections;
use crate::service::{
    Actor, Audience, Ctx, END_GRACE_MS, Handled, REMOVED_KEEP_MS, ServiceError, event_envelope, ok,
};
use crate::{
    repo::members::admin as mr_members,
    service::members::{view, visibility},
};

/// Ends `target`'s membership (`banned`, or `left` by a kick) in this transaction: the rows
/// membership granted go, its binding ends, and after commit its live connection gets
/// `member.removed` (and `BANNED`) before it closes. Others get `member.left` (live), the
/// subject's moderators `membership.updated`, and viewers of channels that lost a member
/// override `channel.updated`.
///
/// # Errors
/// SQLite or serialisation errors.
pub fn end(ctx: &mut Ctx<'_>, target: &Actor, banned: bool) -> Result<(), ServiceError> {
    let (c, m, now) = (target.community, target.id(), ctx.now_ms);
    let was_bound = target.state() != S::Left;
    let channels = mr_members::remove(ctx.tx, c, m, banned, now)?;
    connections::end_member(ctx.tx, c, m, now.saturating_add(END_GRACE_MS))?;
    if was_bound {
        let reason = if banned {
            RemovalReason::Banned
        } else {
            RemovalReason::Kicked
        };
        let keep = now.saturating_add(REMOVED_KEEP_MS);
        connections::end_removed(ctx.tx, c, m, &serde_json::to_string(&reason)?, keep)?;
        let removed = Event::MemberRemoved(MemberRemoved { reason });
        let mut texts = vec![event_envelope(
            &removed,
            c,
            None,
            "live",
            now,
            Some(ctx.actor()?.id()),
        )?];
        if banned {
            texts.push(serde_json::to_string(&ResponseEnvelope::error(
                None,
                ErrorBody::banned(),
            ))?);
        }
        ctx.changes.removed.push((c, m, reason, texts));
        ctx.emit_live(
            Audience::Admitted { except: Some(m) },
            &Event::MemberLeft(MemberLeft { member_id: m }),
        )?;
    }
    let mods = view::with_holders(
        ctx,
        None,
        &[Permissions::APPROVE_MEMBERS, Permissions::KICK_MEMBERS],
    )?;
    let state = if banned { S::Banned } else { S::Left };
    let event = Event::MembershipUpdated(MembershipUpdated {
        member_id: m,
        state,
        until: None,
    });
    ctx.emit_member(&Audience::Members(mods), &event)?;
    visibility::channels_updated(ctx, &channels)
}

/// `member.kick`: `KICK_MEMBERS`, not self, H1, H2; the member is `probation`, `active` or
/// `suspended`. It moves to `left` (`kicked`); audited.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `NOT_FOUND`, `CONFLICT`, `INTERNAL`.
pub fn kick(ctx: &mut Ctx<'_>, body: &Kick) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    let now = ctx.now_ms;
    let target = view::target(ctx, body.member_id)?;
    checks::kick_or_ban(&actor.party(now), &target.party(now)).map_err(|r| ctx.refuse(&r))?;
    view::require_member(ctx, &target)?;
    end(ctx, &target, false)?;
    ctx.audit(
        "member.kick",
        ("member", Some(target.id().as_bytes().to_vec())),
        None,
        body.reason.clone(),
        &json!({ "state": [target.state(), S::Left] }),
    )?;
    ok(&Empty {})
}
