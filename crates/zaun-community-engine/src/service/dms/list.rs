//! `dm.list` (specification §8.15).

use zaun_community_protocol::command::dm::Channels;

use crate::repo::dms;
use crate::service::common::views;
use crate::service::{ChannelView, Ctx, Handled, ok};

/// `dm.list`: the DMs the actor has open.
pub(crate) fn list(ctx: &mut Ctx<'_>) -> Handled {
    let actor = ctx.actor()?.clone();
    let mut channels = Vec::new();
    for d in dms::open_of(ctx.tx, actor.community, actor.id())? {
        if let Some(view) = ChannelView::load(ctx.tx, actor.community, d.channel_id)? {
            channels.push(views::channel(&view, None));
        }
    }
    ok(&Channels { channels })
}
