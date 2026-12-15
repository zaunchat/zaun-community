//! `channel.create` (specification §8.2, permissions §2.3, §4.4). Listing channels is
//! `sync.snapshot{part: "channels"}` (§10.1); the specification has no `channel.list`.

use serde_json::json;
use zaun_community_protocol::command::channel::Create;
use zaun_community_protocol::event::ChannelCreated;
use zaun_community_protocol::ids::RoleId;
use zaun_community_protocol::limits::CHANNELS_PER_COMMUNITY;
use zaun_community_protocol::model::{ChannelKind, HistoryAccess};
use zaun_community_protocol::permissions::overrides::{
    OverrideSubject, OverrideWrite, override_edit, validate_override,
};
use zaun_community_protocol::permissions::{Channel, Override, OverrideTarget, Resolved};

use crate::prelude::*;
use crate::repo::channels::ChannelRecord;
use crate::repo::{channels, counters, overrides, roles};
use crate::service::channels::view::grant_floors_for_channel;
use crate::service::common::views;

/// `channel.create`: `MANAGE_CHANNELS` (and in the parent category), overrides checked as by
/// `channel.permissions.update` in the channel being created,
/// the announcement default, floors for every member who can view it, `channel.created` to
/// those members, and an audit entry.
///
/// # Errors
/// `FORBIDDEN`, `NOT_FOUND` (parent, override target), `BAD_REQUEST`,
/// `CONFLICT{limit_reached}`, `INTERNAL`.
pub fn create(ctx: &mut Ctx<'_>, body: &Create) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    let existing = channels::list(ctx.tx, c)?;
    if existing.len() >= CHANNELS_PER_COMMUNITY {
        return Err(ErrorBody::conflict(Reason::LimitReached).into());
    }
    let parent = match body.parent_id {
        Some(p) => {
            let parent = ctx.visible_channel(p)?;
            if parent.rec.kind != ChannelKind::Category {
                return Err(ErrorBody::bad_request(Some("parent_id")).into());
            }
            let chp = ctx.chp(&parent)?;
            chp.require(Permissions::MANAGE_CHANNELS)
                .map_err(|d| ctx.deny(&d))?;
            Some(parent)
        }
        None => None,
    };
    let list = match &body.overrides {
        Some(given) => {
            let chp = would_be_chp(ctx, body.kind, parent.as_ref())?;
            // Overrides as for `channel.permissions.update` (§8.2): `VIEW_CHANNEL` +
            // `MANAGE_ROLES` in the channel. Dropping an announcement channel's default
            // deny with `[]` is an override decision too.
            if !given.is_empty() || body.kind == ChannelKind::Announcement {
                chp.require(Permissions::VIEW_CHANNEL | Permissions::MANAGE_ROLES)
                    .map_err(|d| ctx.deny(&d))?;
            }
            checked_overrides(ctx, chp.effective, given)?
        }
        None if body.kind == ChannelKind::Announcement => vec![Override {
            target: OverrideTarget::Role(RoleId::EVERYONE),
            allow: Permissions::empty(),
            deny: Permissions::SEND_MESSAGES,
        }],
        None => Vec::new(),
    };
    let id = ctx.new_id(ChannelId::random)?;
    let siblings = existing
        .iter()
        .filter(|r| r.parent_id == body.parent_id)
        .count();
    let rec = ChannelRecord {
        channel_id: id,
        kind: body.kind,
        name: body.name.clone(),
        topic: body.topic.clone(),
        parent_id: body.parent_id,
        position: body
            .position
            .unwrap_or(u32::try_from(siblings).unwrap_or(u32::MAX)),
        sync_with_parent: body.parent_id.is_some() && list.is_empty(),
        slowmode_s: body.slowmode_s.unwrap_or(0),
        locked: false,
        typing: body.typing.unwrap_or_default(),
        retention_s: body.retention.and_then(|r| r.max_age_s),
        retention_count: body.retention.and_then(|r| r.max_count),
        // An encrypted channel's members read from when they were added (ADR-0023).
        history: if body.encrypted {
            HistoryAccess::SinceJoined
        } else {
            HistoryAccess::Full
        },
        history_rev: 1,
        created_at: ctx.now_ms,
        user_limit: body.user_limit,
        encrypted: body.encrypted,
        bitrate: body.bitrate,
    };
    channels::insert(ctx.tx, c, &rec)?;
    counters::create_channel(ctx.tx, c, id)?;
    for o in &list {
        overrides::upsert(ctx.tx, c, id, o)?;
    }
    grant_floors_for_channel(ctx.tx, c, id, ctx.now_ms)?;
    let view = ChannelView::load(ctx.tx, c, id)?
        .ok_or_else(|| ServiceError::Internal("channel vanished".into()))?;
    let object = views::channel(&view, None);
    let event = Event::ChannelCreated(Box::new(ChannelCreated {
        channel: object.clone(),
        reason: None,
    }));
    ctx.emit_member(&Audience::ChannelViewers(id), &event)?;
    let mut changes =
        json!({ "name": [null, rec.name], "kind": [null, channels::kind_text(rec.kind)] });
    if rec.encrypted {
        changes["encrypted"] = json!([null, true]);
    }
    ctx.audit(
        "channel.create",
        ("channel", Some(id.as_bytes().to_vec())),
        Some(id),
        None,
        &changes,
    )?;
    ok(&object)
}

/// The actor's permissions in the channel being created, before its own overrides: its kind's
/// mask and, under a parent, the parent's overrides it would sync with (§2.4). Checking the
/// initial overrides against these, never against themselves, keeps an actor from granting
/// itself what it is checked for.
// SPEC: §8.2 says "overrides as for `channel.permissions.update`"; the channel does not exist
// yet, so "in that channel" is read as the new channel without the overrides being checked.
fn would_be_chp(
    ctx: &Ctx<'_>,
    kind: ChannelKind,
    parent: Option<&ChannelView>,
) -> Result<Resolved, ServiceError> {
    let input = Channel {
        kind,
        overrides: &[],
        parent_overrides: parent.map(|p| p.overrides.as_slice()),
        sync_with_parent: parent.is_some(),
        locked: false,
        participants: None,
    };
    Ok(ctx.actor()?.resolver(ctx.now_ms).channel(&input))
}

/// Validates initial overrides like `channel.permissions.update` (permissions §2.2, §4.4):
/// shape, existing targets, and the actor's hierarchy and held bits (`chp` of the channel
/// being created). Empty overrides are dropped.
fn checked_overrides(
    ctx: &Ctx<'_>,
    cp: Permissions,
    given: &[zaun_community_protocol::command::object::Override],
) -> Result<Vec<Override>, ServiceError> {
    let actor = ctx.actor()?;
    let party = actor.party(ctx.now_ms);
    let mut out = Vec::new();
    for w in given {
        let o = views::stored_override(w);
        let write = validate_override(None, o.allow, o.deny)
            .map_err(|_| ErrorBody::bad_request(Some("overrides")))?;
        let subject = match o.target {
            OverrideTarget::Role(r) => {
                let role =
                    roles::get(ctx.tx, actor.community, r)?.ok_or_else(ErrorBody::not_found)?;
                OverrideSubject::Role(u32::try_from(role.position).unwrap_or(0))
            }
            OverrideTarget::Member(m) => {
                let target = Actor::load(ctx.tx, actor.community, m, ctx.now_ms)?
                    .ok_or_else(ErrorBody::not_found)?;
                OverrideSubject::Member(target.party(ctx.now_ms))
            }
        };
        let none = (Permissions::empty(), Permissions::empty());
        override_edit(&party, cp, subject, none, (o.allow, o.deny)).map_err(|r| ctx.refuse(&r))?;
        if write == OverrideWrite::Store {
            out.push(o);
        }
    }
    Ok(out)
}
