//! `channel.delete` (specification §8.2, permissions §4.4).

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::channel::Delete;
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::event::{ChannelDeleted, Event};
use zaun_community_protocol::model::ChannelKind;

use crate::repo::channels;
use crate::service::channels::shared::{announce, audit, object, reload, target};
use crate::service::channels::sync;
use crate::service::channels::visibility::{Viewers, settle};
use crate::service::community::update::clear_system_channel;
use crate::service::{Audience, ChannelView, Ctx, Handled, ok};

/// `channel.delete`: `VIEW_CHANNEL` + `MANAGE_CHANNELS` in the channel. Its viewers get
/// `channel.deleted`; a category's children move to the top level with copies of their
/// effective overrides (`channel.updated` to their viewers); a system channel is cleared.
/// The channel's messages, overrides, floors and landing invitations go with it.
///
/// # Errors
/// `NOT_FOUND`, `FORBIDDEN`, `INTERNAL`.
pub(crate) fn delete(ctx: &mut Ctx<'_>, body: &Delete) -> Handled {
    let view = target(ctx, body.channel_id)?;
    ctx.require(Some(&view), false, Permissions::empty())?;
    let (c, ch) = (ctx.community()?, view.id());
    let children: Vec<ChannelView> = if view.rec.kind == ChannelKind::Category {
        ChannelView::all(ctx.tx, c)?
            .into_iter()
            .filter(|v| v.rec.parent_id == Some(ch))
            .collect()
    } else {
        Vec::new()
    };
    let ids: Vec<_> = children.iter().map(ChannelView::id).collect();
    let before = Viewers::capture(ctx.tx, c, &ids, ctx.now_ms)?;
    // The audience is resolved now, while the channel still exists.
    let event = Event::ChannelDeleted(ChannelDeleted {
        channel_id: ch,
        reason: None,
    });
    ctx.emit_member(&Audience::ChannelViewers(ch), &event)?;
    for child in &children {
        sync::detach(ctx, child)?;
        let mut rec = child.rec.clone();
        rec.parent_id = None;
        rec.sync_with_parent = false;
        channels::admin::update(ctx.tx, c, &rec)?;
    }
    clear_system_channel(ctx, ch)?;
    channels::admin::delete(ctx.tx, c, ch)?;
    let diff = settle(ctx, &before)?;
    for child in &children {
        let id = child.id();
        let now = object(&reload(ctx, id)?);
        let kept = diff.get(&id).map(|d| d.kept.clone()).unwrap_or_default();
        announce(ctx, &now, kept)?;
        let moved = json!({ "parent_id": [ch, null], "sync_with_parent": [child.rec.sync_with_parent, false] });
        audit(ctx, "channel.update", id, &moved)?;
    }
    let gone = json!({ "name": [view.rec.name, null], "kind": [channels::kind_text(view.rec.kind), null] });
    audit(ctx, "channel.delete", ch, &gone)?;
    ok(&Empty {})
}
