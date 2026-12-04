//! `sync.snapshot` and `sync.ack` (specification §10.1, §10.5). Stream reads are in
//! `sync_read.rs`.

use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::command::sync::{
    Ack, CommunitySnapshot, PageCursor, Snapshot, SnapshotItem, SnapshotPage, SnapshotPart,
};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::limits::{PAGE_BYTES, SNAPSHOT_PAGE};
use zaun_community_protocol::model::ChannelKind;

use super::budget::{fit, json_len};
use super::{ChannelView, Ctx, Handled, ok, views};
use crate::repo::{communities, counters, delivery, roles};

/// `sync.snapshot`: one part, paged by id (§10.1): at most `limit` items, cut sooner when
/// their JSON would pass `PAGE_BYTES` (the first always goes), `next` resuming after the
/// last one sent.
///
/// # Errors
/// `NOT_FOUND` if the community row vanished, `INTERNAL`.
pub fn snapshot(ctx: &mut Ctx<'_>, body: &Snapshot) -> Handled {
    let actor = ctx.actor()?.clone();
    let c = actor.community;
    let as_of_member_seq = counters::member(ctx.tx, c, actor.id())?.head;
    let limit = body.limit.map_or(SNAPSHOT_PAGE, |l| l as usize);
    let after = body.after.map_or([0u8; 16], |p| p.0);
    let mut items: Vec<([u8; 16], SnapshotItem)> = Vec::new();
    match body.part {
        SnapshotPart::Community => {
            let rec = communities::get(ctx.tx, c)?.ok_or_else(ErrorBody::not_found)?;
            let (descriptor, delegation) = views::pair_unless_held(&rec, ctx.session.held_pair);
            let item = CommunitySnapshot {
                profile: views::profile(&rec),
                descriptor,
                delegation,
                member: views::member(ctx.tx, c, &actor.member, true)?,
            };
            items.push(([0u8; 16], SnapshotItem::Community(Box::new(item))));
        }
        SnapshotPart::Roles => {
            let mut all = roles::list(ctx.tx, c)?;
            all.sort_by_key(|r| *r.role_id.as_bytes());
            for r in all
                .iter()
                .filter(|r| *r.role_id.as_bytes() > after || body.after.is_none())
            {
                items.push((*r.role_id.as_bytes(), SnapshotItem::Role(views::role(r))));
            }
        }
        SnapshotPart::Channels => {
            for view in ChannelView::all_for(ctx.tx, &actor)? {
                let id = *view.id().as_bytes();
                if (id > after || body.after.is_none()) && view.visible_to(&actor, ctx.now_ms) {
                    let head = counters::channel(ctx.tx, c, view.id())?.head;
                    let mut object = views::channel(&view, Some(head));
                    if view.rec.kind == ChannelKind::Voice {
                        object.voice_participants =
                            Some(super::voice_roster(ctx.tx, c, view.id())?);
                    }
                    items.push((id, SnapshotItem::Channel(Box::new(object))));
                }
            }
        }
    }
    let mut more = items.len() > limit;
    items.truncate(limit);
    let room = PAGE_BYTES.saturating_sub(json_len(&SnapshotPage {
        as_of_member_seq,
        items: Vec::new(),
        next: Some(PageCursor([0u8; 16])),
    }));
    more |= fit(&mut items, room, |(_, item)| json_len(item));
    let next = if more {
        items.last().map(|(id, _)| PageCursor(*id))
    } else {
        None
    };
    ok(&SnapshotPage {
        as_of_member_seq,
        items: items.into_iter().map(|(_, i)| i).collect(),
        next,
    })
}

/// `sync.ack`: records the cursors (forward only) and frees the in-flight window (§10.5).
/// Not idempotency-recorded.
///
/// # Errors
/// `INTERNAL`.
pub fn ack(ctx: &mut Ctx<'_>, body: &Ack) -> Handled {
    let actor = ctx.actor()?;
    let (c, m) = (actor.community, actor.id());
    let channels: Vec<_> = body
        .channels
        .iter()
        .map(|x| (x.channel_id, x.seq))
        .collect();
    delivery::record_ack(ctx.tx, c, m, body.member, &channels, ctx.now_ms)?;
    ctx.changes.ack = Some((body.member, channels));
    ok(&Empty {})
}
