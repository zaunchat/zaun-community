//! `message.send`, `message.edit`, `message.delete` (specification §8.5, §8.7).

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::message::{Send, Sent};
use zaun_community_protocol::command::object::Mentions;
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::event::{Event, MessageCreated};
use zaun_community_protocol::ids::{ChannelId, MessageId};
use zaun_community_protocol::model::{ChannelKind, MembershipState};
use zaun_community_protocol::permissions::Resolved;

use super::{Actor, ChannelView, Ctx, Handled, ServiceError, ok};
use crate::repo::messages::{self, FLAG_MENTION_EVERYONE, MessageRecord};
use crate::repo::{delivery, member_state, roles};

/// The channel of a channel-scoped command: the envelope's `channel_id` (§7.1).
///
/// # Errors
/// `BAD_REQUEST{field: "channel_id"}` when absent.
pub fn channel_of(ctx: &Ctx<'_>) -> Result<ChannelId, ServiceError> {
    ctx.envelope
        .channel_id
        .ok_or_else(|| ErrorBody::bad_request(Some("channel_id")).into())
}

/// Whether text contains a link, for `EMBED_LINKS` (§8.5).
// SPEC: §8.5 does not define "contains a URL"; a scheme separator or a `www.` prefix counts.
fn has_link(text: &str) -> bool {
    text.contains("://") || text.to_ascii_lowercase().contains("www.")
}

/// `message.send`.
///
/// # Errors
/// `NOT_FOUND`, `FORBIDDEN`, `TIMED_OUT`, `SLOWMODE_ACTIVE`, `UNSUPPORTED_FEATURE`,
/// `BAD_REQUEST`, `INTERNAL`.
pub fn send(ctx: &mut Ctx<'_>, body: &Send) -> Handled {
    let ch = channel_of(ctx)?;
    let view = ctx.visible_channel(ch)?;
    if view.rec.kind == ChannelKind::Category {
        return Err(ErrorBody::bad_request(Some("channel_id")).into());
    }
    if !body.attachments.is_empty() {
        return Err(ErrorBody::unsupported_feature("attachments").into());
    }
    let cond = if has_link(&body.content) {
        Permissions::EMBED_LINKS
    } else {
        Permissions::empty()
    };
    let chp = ctx.require(Some(&view), false, cond)?;
    let actor = ctx.actor()?.clone();
    check_slowmode(ctx, &actor, &view, &chp)?;
    if let Some(r) = body.reply_to {
        match messages::get(ctx.tx, actor.community, r)? {
            Some(m) if m.channel_id == ch && m.content.is_some() => {}
            _ => return Err(ErrorBody::not_found().into()),
        }
    }
    let mentions = honoured_mentions(ctx, &actor, &chp, body.mentions.clone().unwrap_or_default())?;
    let message_id = ctx.new_id(MessageId::random)?;
    let event = Event::MessageCreated(MessageCreated {
        message_id,
        author_id: actor.id(),
        content: body.content.clone(),
        reply_to: body.reply_to,
        mentions: mentions.clone(),
        attachments: Vec::new(),
    });
    let sequence = ctx.emit_channel(ch, &event)?;
    let rec = MessageRecord {
        message_id,
        channel_id: ch,
        created_seq: sequence,
        author: actor.id(),
        content: Some(body.content.clone()),
        reply_to: body.reply_to,
        flags: if mentions.everyone {
            FLAG_MENTION_EVERYONE
        } else {
            0
        },
        policy_rev: view.rec.history_rev,
        created_at: ctx.now_ms,
        edited_at: None,
    };
    messages::insert(ctx.tx, actor.community, &rec)?;
    delivery::slowmode_touch(ctx.tx, actor.community, ch, actor.id(), ctx.now_ms)?;
    ok(&Sent {
        message_id,
        sequence,
        timestamp: ctx.now_ms,
    })
}

/// §8.7: `max(slowmode_s, forced)`; `BYPASS_SLOWMODE` skips the channel's part only; the
/// owner skips both.
fn check_slowmode(
    ctx: &Ctx<'_>,
    actor: &Actor,
    view: &ChannelView,
    chp: &Resolved,
) -> Result<(), ServiceError> {
    if actor.is_owner {
        return Ok(());
    }
    let own = if chp.has(Permissions::BYPASS_SLOWMODE) {
        0
    } else {
        view.rec.slowmode_s
    };
    let secs = u64::from(own.max(actor.forced_slowmode_s));
    if secs == 0 {
        return Ok(());
    }
    if let Some(last) = delivery::slowmode_last(ctx.tx, actor.community, view.id(), actor.id())? {
        let until = last.saturating_add(secs * 1000);
        if ctx.now_ms < until {
            return Err(ErrorBody::slowmode_active(until - ctx.now_ms).into());
        }
    }
    Ok(())
}

/// Mentions the host honours (§8.5): `everyone` and non-mentionable roles only with
/// `MENTION_EVERYONE`; unknown members and roles are dropped silently.
fn honoured_mentions(
    ctx: &Ctx<'_>,
    actor: &Actor,
    chp: &Resolved,
    m: Mentions,
) -> Result<Mentions, ServiceError> {
    let mass = chp.has(Permissions::MENTION_EVERYONE);
    let mut roles_out = Vec::new();
    for r in m.roles {
        if let Some(role) = roles::get(ctx.tx, actor.community, r)?
            && (role.mentionable || mass)
        {
            roles_out.push(r);
        }
    }
    // Only the mentioned ids are looked up (none when nobody is mentioned); the list keeps
    // its order and duplicates.
    let mut members = Vec::with_capacity(m.members.len());
    for x in m.members {
        if member_state::state_of(ctx.tx, actor.community, x)?
            .is_some_and(|s| matches!(s, MembershipState::Probation | MembershipState::Active))
        {
            members.push(x);
        }
    }
    Ok(Mentions {
        everyone: m.everyone && mass,
        members,
        roles: roles_out,
    })
}
