//! `dm.open` (specification §8.15): the DM between a bot and a member, created when there is
//! none, reopened when the actor had closed it and may.

use zaun_community_protocol::command::dm::Open;
use zaun_community_protocol::envelope::RateCategory;
use zaun_community_protocol::envelope::{ErrorBody, RateScope, Reason};
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};
use zaun_community_protocol::limits::DM_OPENS_PER_MINUTE;
use zaun_community_protocol::model::{ChannelKind, HistoryAccess};

use crate::repo::channels::{self, ChannelRecord};
use crate::repo::dms::{self, DmRow};
use crate::repo::{counters, delivery, members};
use crate::service::{Audience, ChannelView, Ctx, Handled, ServiceError, common::views, ok};

const MINUTE_MS: u64 = 60_000;

/// The two sides of a DM: which member is the bot, which the person, and who acts.
struct Pair {
    bot: MemberId,
    person: MemberId,
    actor_is_bot: bool,
}

fn closed() -> ServiceError {
    ErrorBody::forbidden(None, Some(Reason::DmsClosed)).into()
}

/// Works out the pair, and whether the bot takes DMs (`dms` capability, enabled).
fn pair(
    ctx: &Ctx<'_>,
    c: CommunityId,
    me: MemberId,
    other: MemberId,
) -> Result<Pair, ServiceError> {
    let target = members::get(ctx.tx, c, other)?
        .filter(|m| m.state.is_admitted())
        .ok_or_else(ErrorBody::not_found)?;
    let mine = dms::bot_grants(ctx.tx, c, me)?;
    let theirs = dms::bot_grants(ctx.tx, c, target.member_id)?;
    let (bot, person, actor_is_bot, (state, grants)) = match (mine, theirs) {
        (Some(g), None) => (me, other, true, g),
        (None, Some(g)) => (other, me, false, g),
        // A DM is always between one bot and one person.
        _ => return Err(ErrorBody::bad_request(Some("member_id")).into()),
    };
    let grants = crate::bot_policy::effective(ctx.host.bots.as_ref(), &grants);
    let running = matches!(state.as_str(), "enabled" | "pending_approval");
    let takes_dms = running && grants.capabilities.dms;
    match (takes_dms, actor_is_bot) {
        (true, _) => Ok(Pair {
            bot,
            person,
            actor_is_bot,
        }),
        (false, true) => Err(ErrorBody::forbidden(None, None).into()),
        (false, false) => Err(closed()),
    }
}

/// `dm.open`.
///
/// # Errors
/// `NOT_FOUND` (no such admitted member), `BAD_REQUEST{member_id}` (not one bot and one
/// person), `FORBIDDEN{reason:"dms_closed"}`, `RATE_LIMITED{category:"dms"}`, `INTERNAL`.
pub fn open(ctx: &mut Ctx<'_>, body: &Open) -> Handled {
    let actor = ctx.actor()?.clone();
    let c = actor.community;
    if body.member_id == actor.id() {
        return Err(ErrorBody::bad_request(Some("member_id")).into());
    }
    let p = pair(ctx, c, actor.id(), body.member_id)?;
    let ch = match dms::by_pair(ctx.tx, c, p.bot, p.person)? {
        Some(d) => reopen(ctx, c, &p, &d)?,
        None => create(ctx, c, &p)?,
    };
    let view = ChannelView::load(ctx.tx, c, ch)?
        .ok_or_else(|| ServiceError::Internal("dm vanished".into()))?;
    ok(&views::channel(&view, None))
}

/// An existing DM: the bot may use it only while the person allows; reopening announces it
/// again to the actor's own stream.
fn reopen(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    p: &Pair,
    d: &DmRow,
) -> Result<ChannelId, ServiceError> {
    if p.actor_is_bot && (d.member_closed || !dms::dms_from_bots(ctx.tx, c, p.person)?) {
        return Err(closed());
    }
    let me = if p.actor_is_bot { p.bot } else { p.person };
    if d.closed_for(me) {
        dms::set_closed(ctx.tx, c, d.channel_id, p.actor_is_bot, false)?;
        announce(ctx, c, d.channel_id, vec![me])?;
    }
    Ok(d.channel_id)
}

/// A new DM channel, floors for both, `dm.created` to both.
fn create(ctx: &mut Ctx<'_>, c: CommunityId, p: &Pair) -> Result<ChannelId, ServiceError> {
    let now = ctx.now_ms;
    if p.actor_is_bot {
        if !dms::dms_from_bots(ctx.tx, c, p.person)? {
            return Err(closed());
        }
        let since = now.saturating_sub(MINUTE_MS);
        if dms::opened_since(ctx.tx, c, p.bot, since)? >= DM_OPENS_PER_MINUTE {
            return Err(ErrorBody::rate_limited(
                MINUTE_MS,
                RateScope::Member,
                Some(RateCategory::Dms),
            )
            .into());
        }
    }
    let id = ctx.new_id(ChannelId::random)?;
    let rec = ChannelRecord {
        channel_id: id,
        kind: ChannelKind::Text,
        name: "dm".to_owned(),
        topic: None,
        parent_id: None,
        position: 0,
        sync_with_parent: false,
        slowmode_s: 0,
        locked: false,
        // Two participants: names reveal nothing the DM does not.
        typing: zaun_community_protocol::model::TypingMode::Named,
        retention_s: None,
        retention_count: None,
        history: HistoryAccess::Full,
        history_rev: 1,
        created_at: now,
        user_limit: None,
    };
    channels::insert(ctx.tx, c, &rec)?;
    counters::create_channel(ctx.tx, c, id)?;
    let opener = if p.actor_is_bot { p.bot } else { p.person };
    dms::insert(
        ctx.tx,
        c,
        &DmRow {
            channel_id: id,
            bot_member: p.bot,
            member_id: p.person,
            opened_by: opener,
            created_at: now,
            bot_closed: false,
            member_closed: false,
            member_spoke: false,
        },
    )?;
    for m in [p.bot, p.person] {
        // A DM participant has had access since the DM began (§8.15).
        delivery::set_floor(ctx.tx, c, m, id, 1, 0, now)?;
    }
    announce(ctx, c, id, vec![p.bot, p.person])?;
    Ok(id)
}

fn announce(
    ctx: &mut Ctx<'_>,
    c: CommunityId,
    ch: ChannelId,
    to: Vec<MemberId>,
) -> Result<(), ServiceError> {
    let view = ChannelView::load(ctx.tx, c, ch)?
        .ok_or_else(|| ServiceError::Internal("dm vanished".into()))?;
    let event = Event::DmCreated(Box::new(views::channel(&view, None)));
    ctx.emit_member(&Audience::Members(to), &event)?;
    Ok(())
}
