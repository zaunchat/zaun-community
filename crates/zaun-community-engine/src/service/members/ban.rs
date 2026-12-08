//! `member.ban` (specification §8.3, governance.md §8; `schema.md` "A ban is one
//! transaction"): one member, or up to 100 in one transaction (`member_ids`, S11).

use serde_json::json;
use zaun_community_protocol::command::member::{
    BanDone, BanMember, BanRefusal, BanRefused, Banned,
};
use zaun_community_protocol::event::{MemberBanChanged, MessagesBulkDeleted};
use zaun_community_protocol::ids::{BanId, MessageId};
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::{ConflictReason, Refusal, Top, members as checks};

use crate::prelude::*;
use crate::repo::bans::NewBan;
use crate::repo::{bans, messages};
use crate::service::members::end;

/// Most message ids in one `messages.bulk_deleted` event (§9.2).
const BULK_MAX: usize = 1_000;

/// `member.ban`: `BAN_MEMBERS`; per target not self, H1, H2, any state but `banned` (a member
/// that left can be banned so it cannot return). Records the ban under the member-key hash
/// with the actor's top position (S4), ends the membership like a kick (state `banned`,
/// `BANNED` to the live session), deletes the member's recent messages and revokes its
/// invitations when asked, stops it if it is a hosted bot; audited per member. With
/// `member_id` a refusal is the command's error; with `member_ids` it is listed in `refused`.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `NOT_FOUND`, `CONFLICT`, `INTERNAL`.
pub fn ban(ctx: &mut Ctx<'_>, body: &BanMember) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    let mut out = Banned {
        banned: Vec::new(),
        refused: Vec::new(),
    };
    for &m in body.targets() {
        match check(ctx, &actor, m)? {
            Ok(target) => {
                let ban_id = apply(ctx, &actor, &target, body)?;
                out.banned.push(BanDone {
                    member_id: m,
                    ban_id,
                });
            }
            Err((reason, _)) if body.is_bulk() => {
                out.refused.push(BanRefused {
                    member_id: m,
                    reason,
                });
            }
            Err((_, refusal)) => return Err(refusal),
        }
    }
    ok(&out)
}

type Checked = Result<Actor, (BanRefusal, ServiceError)>;

/// Loads target `m` and checks it: exists, not self, H1, H2, not already banned.
fn check(ctx: &Ctx<'_>, actor: &Actor, m: MemberId) -> Result<Checked, ServiceError> {
    let now = ctx.now_ms;
    let Some(target) = Actor::load(ctx.tx, actor.community, m, now)? else {
        return Ok(Err((BanRefusal::NotFound, ErrorBody::not_found().into())));
    };
    if let Err(r) = checks::kick_or_ban(&actor.party(now), &target.party(now)) {
        let reason = if m == actor.id() {
            BanRefusal::Myself
        } else {
            BanRefusal::Hierarchy
        };
        return Ok(Err((reason, ctx.refuse(&r))));
    }
    if target.state() == S::Banned {
        let r = Refusal::Conflict(ConflictReason::WrongState);
        return Ok(Err((BanRefusal::AlreadyBanned, ctx.refuse(&r))));
    }
    Ok(Ok(target))
}

/// Bans one checked target.
fn apply(
    ctx: &mut Ctx<'_>,
    actor: &Actor,
    target: &Actor,
    body: &BanMember,
) -> Result<BanId, ServiceError> {
    let (c, m, now) = (actor.community, target.id(), ctx.now_ms);
    let ban_id = ctx.new_id(BanId::random)?;
    let record = NewBan {
        ban_id,
        key_hash: target.member.member_key_hash,
        member: m,
        actor: actor.id(),
        reason: body.reason.clone(),
        actor_position: match actor.party(now).top {
            Top::Owner => None,
            Top::Position(p) => Some(p),
        },
    };
    bans::insert(ctx.tx, c, &record, now)?;
    if body.delete_messages_s > 0 {
        let since = now.saturating_sub(body.delete_messages_s.saturating_mul(1000));
        delete_messages(ctx, bans::messages_since(ctx.tx, c, m, since)?)?;
    }
    // SPEC: the body's `revoke_invites` (default true) decides; `admission_policy`'s
    // `revoke_invites_on_ban` column has no command that sets it.
    if body.revoke_invites {
        bans::revoke_invites(ctx.tx, c, m, now)?;
    }
    end::end(ctx, target, true)?;
    ban_changed(ctx, true, m, body.reason.clone())?;
    ctx.audit(
        "member.ban",
        ("member", Some(m.as_bytes().to_vec())),
        None,
        body.reason.clone(),
        &json!({ "state": [target.state(), S::Banned] }),
    )?;
    // A banned hosted bot is disabled and stopped (§8.13).
    crate::service::bots::member_removed(ctx, c, m)?;
    Ok(ban_id)
}

/// `member.banned` (or `member.unbanned`) of `m` to the holders of `BAN_MEMBERS` or
/// `VIEW_AUDIT_LOG` (§9.2); the envelope's actor is the moderator.
///
/// # Errors
/// SQLite or serialisation errors.
pub(crate) fn ban_changed(
    ctx: &mut Ctx<'_>,
    banned: bool,
    m: MemberId,
    reason: Option<String>,
) -> Result<(), ServiceError> {
    let audience = crate::service::members::view::with_holders(
        ctx,
        None,
        &[Permissions::BAN_MEMBERS, Permissions::VIEW_AUDIT_LOG],
    )?;
    let body = MemberBanChanged {
        member_id: m,
        reason,
    };
    let event = if banned {
        Event::MemberBanned(body)
    } else {
        Event::MemberUnbanned(body)
    };
    ctx.emit_member(&Audience::Members(audience), &event)
}

/// Tombstones `found` (sorted by channel) and appends one `messages.bulk_deleted` per channel
/// and per [`BULK_MAX`] ids.
fn delete_messages(
    ctx: &mut Ctx<'_>,
    found: Vec<(ChannelId, MessageId)>,
) -> Result<(), ServiceError> {
    let c = ctx.community()?;
    let mut groups: Vec<(ChannelId, Vec<MessageId>)> = Vec::new();
    for (ch, id) in found {
        messages::tombstone(ctx.tx, c, id, ctx.now_ms)?;
        match groups.last_mut() {
            Some((last, ids)) if *last == ch && ids.len() < BULK_MAX => ids.push(id),
            _ => groups.push((ch, vec![id])),
        }
    }
    for (ch, message_ids) in groups {
        ctx.emit_channel(
            ch,
            &Event::MessagesBulkDeleted(MessagesBulkDeleted { message_ids }),
        )?;
    }
    Ok(())
}
