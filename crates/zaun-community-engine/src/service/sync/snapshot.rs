//! `sync.snapshot` and `sync.ack` (specification §10.1, §10.5). Stream reads are in
//! `sync_read.rs`.

use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::command::sync::{
    Ack, CommunitySnapshot, PageCursor, Snapshot, SnapshotItem, SnapshotPage, SnapshotPart,
};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::limits::{PAGE_BYTES, SNAPSHOT_PAGE};
use zaun_community_protocol::model::ChannelKind;

use crate::repo::{communities, counters, roles};
use crate::service::common::budget::{Budget, json_len};
use crate::service::{ChannelView, Ctx, Handled, common::views, ok};

/// `sync.snapshot`: one part, paged by id (§10.1): at most `limit` items, cut sooner when
/// their JSON would pass `PAGE_BYTES` (the first always goes), `next` resuming after the
/// last one sent. Items are built only until the page is full: one more tells that more
/// follow.
///
/// # Errors
/// `NOT_FOUND` if the community row vanished, `INTERNAL`.
pub fn snapshot(ctx: &mut Ctx<'_>, body: &Snapshot) -> Handled {
    let actor = ctx.actor()?.clone();
    let c = actor.community;
    let as_of_member_seq = counters::member(ctx.tx, c, actor.id())?.head;
    let limit = body.limit.map_or(SNAPSHOT_PAGE, |l| l as usize);
    let after = body.after.map_or([0u8; 16], |p| p.0);
    let room = PAGE_BYTES.saturating_sub(json_len(&SnapshotPage {
        as_of_member_seq,
        items: Vec::new(),
        next: Some(PageCursor([0u8; 16])),
    }));
    let mut page = Page::new(limit, room);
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
            page.push([0u8; 16], SnapshotItem::Community(Box::new(item)));
        }
        SnapshotPart::Roles => {
            let mut all = roles::list(ctx.tx, c)?;
            all.sort_by_key(|r| *r.role_id.as_bytes());
            for r in all
                .iter()
                .filter(|r| *r.role_id.as_bytes() > after || body.after.is_none())
            {
                if !page.push(*r.role_id.as_bytes(), SnapshotItem::Role(views::role(r))) {
                    break;
                }
            }
        }
        SnapshotPart::Channels => {
            // `all_for` lists channels in id order, the order `next` pages by.
            for view in ChannelView::all_for(ctx.tx, &actor)? {
                let id = *view.id().as_bytes();
                if (id > after || body.after.is_none()) && view.visible_to(&actor, ctx.now_ms) {
                    let head = counters::channel(ctx.tx, c, view.id())?.head;
                    let mut object = views::channel(&view, Some(head));
                    if view.rec.kind == ChannelKind::Voice {
                        object.voice_participants =
                            Some(crate::service::voice_roster(ctx.tx, c, view.id())?);
                    }
                    if !page.push(id, SnapshotItem::Channel(Box::new(object))) {
                        break;
                    }
                }
            }
        }
    }
    let next = if page.more {
        page.items.last().map(|(id, _)| PageCursor(*id))
    } else {
        None
    };
    ok(&SnapshotPage {
        as_of_member_seq,
        items: page.items.into_iter().map(|(_, i)| i).collect(),
        next,
    })
}

/// A snapshot page being built.
struct Page {
    items: Vec<([u8; 16], SnapshotItem)>,
    limit: usize,
    budget: Budget,
    more: bool,
}

impl Page {
    fn new(limit: usize, room: usize) -> Self {
        Self {
            items: Vec::new(),
            limit,
            budget: Budget::new(room),
            more: false,
        }
    }

    /// Adds `item` if the page has room for it; `false` (and `more`) once it is full.
    fn push(&mut self, id: [u8; 16], item: SnapshotItem) -> bool {
        if self.items.len() >= self.limit || !self.budget.take(json_len(&item)) {
            self.more = true;
            return false;
        }
        self.items.push((id, item));
        true
    }
}

/// `sync.ack`: frees the in-flight window with the cursors (forward only, §10.5); the member
/// cursor is written later (`pipeline/ack.rs`). Not idempotency-recorded. A bound, live
/// connection's ack does not come here (`Engine::fast_ack`); this answers the others.
///
/// # Errors
/// `INTERNAL`.
pub fn ack(ctx: &mut Ctx<'_>, body: &Ack) -> Handled {
    ctx.actor()?;
    let channels: Vec<_> = body
        .channels
        .iter()
        .map(|x| (x.channel_id, x.seq))
        .collect();
    ctx.changes.ack = Some((body.member, channels));
    ok(&Empty {})
}
