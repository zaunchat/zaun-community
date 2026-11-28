//! `message.send`, `message.edit`, `message.delete` (specification §8.5, §8.7).

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::message::{Send, Sent};
use zaun_community_protocol::command::object::Mentions;
use zaun_community_protocol::envelope::{ErrorBody, Reason};
use zaun_community_protocol::event::{Event, MessageCreated};
use zaun_community_protocol::ids::{AttachmentId, ChannelId, MessageId};
use zaun_community_protocol::model::{ChannelKind, MembershipState};
use zaun_community_protocol::permissions::Resolved;

use super::{Actor, ChannelView, Ctx, Handled, ServiceError, ok};
use crate::repo::attachments::{self, AttachmentRecord, State as AttachmentState};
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
    let mut cond = if has_link(&body.content) {
        Permissions::EMBED_LINKS
    } else {
        Permissions::empty()
    };
    if !body.attachments.is_empty() {
        cond |= Permissions::ATTACH_FILES;
    }
    let chp = ctx.require(Some(&view), false, cond)?;
    let actor = ctx.actor()?.clone();
    let files = own_uploads(ctx, &actor, ch, &body.attachments)?;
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
        attachments: files.iter().map(AttachmentRecord::object).collect(),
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
    for (position, file) in files.iter().enumerate() {
        attachments::attach(ctx.tx, actor.community, file.id, message_id, position)?;
    }
    delivery::slowmode_touch(ctx.tx, actor.community, ch, actor.id(), ctx.now_ms)?;
    ok(&Sent {
        message_id,
        sequence,
        timestamp: ctx.now_ms,
    })
}

/// The attachments `message.send` lists: each the sender's own upload to this channel,
/// stored and on no message yet.
///
/// # Errors
/// `NOT_FOUND` for an id that is not the sender's upload to this channel;
/// `CONFLICT{invalid_state}` for one still arriving or already on a message;
/// `UNSUPPORTED_FEATURE` when the host has no attachments.
fn own_uploads(
    ctx: &Ctx<'_>,
    actor: &Actor,
    ch: ChannelId,
    ids: &[AttachmentId],
) -> Result<Vec<AttachmentRecord>, ServiceError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    if ctx.host.attachments.is_none() {
        return Err(ErrorBody::unsupported_feature("attachments").into());
    }
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let rec = attachments::get(ctx.tx, actor.community, *id)?
            .filter(|r| r.uploader == actor.id() && r.channel == ch)
            .ok_or_else(ErrorBody::not_found)?;
        if rec.state != AttachmentState::Stored || rec.message.is_some() {
            return Err(ErrorBody::conflict(Reason::InvalidState).into());
        }
        out.push(rec);
    }
    Ok(out)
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
