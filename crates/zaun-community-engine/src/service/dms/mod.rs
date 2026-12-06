//! Direct messages between a bot and a member (specification §8.15) and the member's settings.
//!
//! A DM is a `channels` row (stored as text) that `dm_channels` marks with its two
//! participants; the permission resolver gives only them anything in it, whatever their roles.
//! Closing hides a DM from the closer's lists; it never changes who can read it.

pub(crate) mod open;
pub(crate) mod rules;

use zaun_community_protocol::command::Command;
use zaun_community_protocol::command::dm::{Channels, Close, Settings, SettingsUpdate};
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::event::{DmClosed, Event};

use crate::repo::dms;
use crate::service::{Audience, ChannelView, Ctx, Handled, common::views, ok};

/// Runs a `dm.*` or `member.settings.*` command.
///
/// # Errors
/// The handler's error.
pub fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::DmOpen(b) => open::open(ctx, b),
        Command::DmClose(b) => close(ctx, b),
        Command::DmList(_) => list(ctx),
        Command::MemberSettingsGet(_) => settings(ctx, None),
        Command::MemberSettingsUpdate(b) => settings(ctx, Some(b)),
        _ => crate::service::not_yet(),
    }
}

/// `dm.close`: hides the DM for the actor; `dm.closed` to its own stream. A member who
/// closes a DM also stops the bot from writing into it until the member opens it again.
fn close(ctx: &mut Ctx<'_>, body: &Close) -> Handled {
    let actor = ctx.actor()?.clone();
    let c = actor.community;
    let d = dms::get(ctx.tx, c, body.channel_id)?
        .filter(|d| d.bot_member == actor.id() || d.member_id == actor.id())
        .ok_or_else(ErrorBody::not_found)?;
    dms::set_closed(ctx.tx, c, d.channel_id, d.bot_member == actor.id(), true)?;
    let event = Event::DmClosed(DmClosed {
        channel_id: d.channel_id,
    });
    ctx.emit_member(&Audience::Members(vec![actor.id()]), &event)?;
    ok(&Empty {})
}

/// `dm.list`: the DMs the actor has open.
fn list(ctx: &mut Ctx<'_>) -> Handled {
    let actor = ctx.actor()?.clone();
    let mut channels = Vec::new();
    for d in dms::open_of(ctx.tx, actor.community, actor.id())? {
        if let Some(view) = ChannelView::load(ctx.tx, actor.community, d.channel_id)? {
            channels.push(views::channel(&view, None));
        }
    }
    ok(&Channels { channels })
}

/// `member.settings.get` and `member.settings.update`.
fn settings(ctx: &mut Ctx<'_>, update: Option<&SettingsUpdate>) -> Handled {
    let actor = ctx.actor()?.clone();
    let c = actor.community;
    if let Some(allow) = update.and_then(|u| u.dms_from_bots) {
        dms::set_dms_from_bots(ctx.tx, c, actor.id(), allow)?;
    }
    ok(&Settings {
        dms_from_bots: dms::dms_from_bots(ctx.tx, c, actor.id())?,
    })
}
