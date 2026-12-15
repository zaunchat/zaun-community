//! `e2ee.roster.get` and `e2ee.roster_due`: who must join or leave an encrypted channel's group.

use rusqlite::Connection;
use zaun_community_protocol::command::e2ee::{Due, Roster, RosterGet};
use zaun_community_protocol::command::object::Opaque;
use zaun_community_protocol::limits::E2EE_MEMBERS_MAX;

use crate::prelude::*;
use crate::repo::{bots, channels, e2ee};
use crate::service::resolve_audience;
use zaun_community_protocol::command::object::BotKind;

/// Whether `m` is a hosted bot: never a key holder, since its keys would be on the host.
pub(crate) fn is_hosted_bot(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
) -> rusqlite::Result<bool> {
    Ok(bots::of_member(conn, c, m)?.is_some_and(|b| b.kind == BotKind::Hosted))
}

/// Channel `ch`'s roster now. Adds are limited to what the group has room for, and each gets a
/// key package set aside (members without one are left out); key packages set aside for
/// members no longer due are released.
///
/// # Errors
/// SQLite errors.
pub(crate) fn compute(
    conn: &Connection,
    c: CommunityId,
    ch: ChannelId,
    now: u64,
) -> rusqlite::Result<Roster> {
    let Some(epoch) = e2ee::epoch(conn, c, ch)? else {
        return Ok(Roster {
            channel_id: ch,
            has_group: false,
            epoch: 0,
            members: Vec::new(),
            add: Vec::new(),
            remove: Vec::new(),
        });
    };
    let members = e2ee::members(conn, c, ch)?;
    let mut viewers = Vec::new();
    for m in resolve_audience(conn, c, &Audience::ChannelViewers(ch), now)? {
        if !is_hosted_bot(conn, c, m)? {
            viewers.push(m);
        }
    }
    let remove: Vec<MemberId> = members
        .iter()
        .filter(|m| !viewers.contains(m))
        .copied()
        .collect();
    let room = E2EE_MEMBERS_MAX.saturating_sub(members.len() - remove.len());
    let mut add = Vec::new();
    for m in viewers.iter().filter(|m| !members.contains(m)) {
        if add.len() == room {
            break;
        }
        if let Some(kp) = e2ee::reserve(conn, c, *m, ch)? {
            add.push(Due {
                member_id: *m,
                key_package: Opaque(kp),
            });
        }
    }
    let keep: Vec<MemberId> = add.iter().map(|d| d.member_id).collect();
    e2ee::release(conn, c, ch, &keep)?;
    Ok(Roster {
        channel_id: ch,
        has_group: true,
        epoch,
        members,
        add,
        remove,
    })
}

/// Tells channel `ch`'s group members what is due, if anything (`e2ee.roster_due`, live).
///
/// # Errors
/// SQLite or serialisation errors.
pub(crate) fn announce(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    ch: ChannelId,
) -> Result<(), ServiceError> {
    let roster = compute(ctx.tx, c, ch, ctx.now_ms)?;
    if !roster.has_group || (roster.add.is_empty() && roster.remove.is_empty()) {
        return Ok(());
    }
    let to = roster.members.clone();
    ctx.emit_live(
        Audience::Members(to),
        &Event::E2eeRosterDue(Box::new(roster)),
    )
}

/// [`announce`] for each encrypted channel among `chs`.
///
/// # Errors
/// SQLite or serialisation errors.
pub(crate) fn announce_channels(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    chs: impl IntoIterator<Item = ChannelId>,
) -> Result<(), ServiceError> {
    for ch in chs {
        if channels::get(ctx.tx, c, ch)?.is_some_and(|r| r.encrypted) {
            announce(ctx, c, ch)?;
        }
    }
    Ok(())
}

/// The encrypted channel `ch`, visible to the actor.
///
/// # Errors
/// `NOT_FOUND`, `BAD_REQUEST{channel_id}` for a channel that is not encrypted.
pub(crate) fn encrypted_channel(ctx: &Ctx<'_>, ch: ChannelId) -> Result<ChannelView, ServiceError> {
    let view = ctx.visible_channel(ch)?;
    if !view.rec.encrypted {
        return Err(ErrorBody::bad_request(Some("channel_id")).into());
    }
    Ok(view)
}

/// The command's channel: the body's, else the envelope's.
///
/// # Errors
/// `BAD_REQUEST{channel_id}` without one.
pub(crate) fn channel_of(
    ctx: &Ctx<'_>,
    body: Option<ChannelId>,
) -> Result<ChannelId, ServiceError> {
    body.or(ctx.envelope.channel_id)
        .ok_or_else(|| ErrorBody::bad_request(Some("channel_id")).into())
}

/// `e2ee.roster.get`.
///
/// # Errors
/// `NOT_FOUND`, `FORBIDDEN`, `BAD_REQUEST`, `INTERNAL`.
pub fn get(ctx: &mut Ctx<'_>, body: &RosterGet) -> Handled {
    let ch = channel_of(ctx, body.channel_id)?;
    let view = encrypted_channel(ctx, ch)?;
    ctx.require(Some(&view), false, Permissions::empty())?;
    let roster = compute(ctx.tx, ctx.community()?, ch, ctx.now_ms)?;
    ok(&roster)
}
