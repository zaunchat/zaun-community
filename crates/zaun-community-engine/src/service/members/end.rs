//! The end of a membership, shared by `member.kick` and `member.ban` (specification §6.1, §8.3;
//! `schema.md` "A ban is one transaction").

use zaun_community_protocol::envelope::ResponseEnvelope;
use zaun_community_protocol::event::{MemberLeft, MemberRemoved, MembershipUpdated, RemovalReason};
use zaun_community_protocol::model::MembershipState as S;

use crate::prelude::*;
use crate::repo::{connections, members};
use crate::service::members::{view, visibility};
use crate::service::{END_GRACE_MS, REMOVED_KEEP_MS, event_envelope};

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
    let channels = members::admin::remove(ctx.tx, c, m, banned, now)?;
    crate::service::dm_requests::member_gone(ctx.tx, c, m, now)?;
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
    // The groups of encrypted channels the member held keys for must remove it (§8.18).
    let groups = crate::repo::e2ee::groups_of(ctx.tx, c, m)?;
    crate::service::e2ee::announce_channels(ctx, c, groups)?;
    visibility::channels_updated(ctx, &channels)
}

/// After a kick: a hosted bot that was the member is disabled and stopped (§8.13); passes
/// the handler's reply through.
///
/// # Errors
/// `NOT_BOUND`, SQLite errors.
pub(crate) fn bot_gone(ctx: &mut Ctx<'_>, m: MemberId, reply: serde_json::Value) -> Handled {
    let c = ctx.community()?;
    crate::service::bots::member_removed(ctx, c, m)?;
    Ok(reply)
}
