//! The catalogue (§8.16): the `expressions` part of `sync.snapshot`, and the events that
//! tell every admitted member of a change, each with the revision it leads to.

use zaun_community_protocol::command::sync::{PageCursor, Snapshot, SnapshotItem, SnapshotPage};
use zaun_community_protocol::expression::rev;
use zaun_community_protocol::limits::PAGE_BYTES;

use crate::prelude::*;
use crate::repo::expressions;
use crate::service::common::budget::{Budget, json_len};

/// `sync.snapshot {part: "expressions"}`: nothing when the client holds the current
/// revision; otherwise the catalogue in id order after `after`, as much as fits a page.
/// Served while the host has expressions turned off too, so existing ones still show.
///
/// # Errors
/// `INTERNAL`.
pub(crate) fn snapshot(ctx: &Ctx<'_>, body: &Snapshot, as_of_member_seq: u64) -> Handled {
    let c = ctx.community()?;
    let all = expressions::list(ctx.tx, c)?;
    let current = rev(&all);
    let mut page = SnapshotPage {
        as_of_member_seq,
        items: Vec::new(),
        next: None,
        rev: Some(current.clone()),
    };
    if body.rev.as_deref() == Some(current.as_str()) {
        return ok(&page);
    }
    let room = PAGE_BYTES.saturating_sub(json_len(&SnapshotPage {
        next: Some(PageCursor([0u8; 16])),
        ..page.clone()
    }));
    let mut budget = Budget::new(room);
    let limit = body.limit.map_or(usize::MAX, |l| l as usize);
    let after = body.after.map(|p| p.0);
    for e in all
        .into_iter()
        .filter(|e| after.is_none_or(|a| *e.expression_id.as_bytes() > a))
    {
        let item = SnapshotItem::Expression(Box::new(e));
        if page.items.len() >= limit || !budget.take(json_len(&item)) {
            page.next = last_id(&page.items).map(PageCursor);
            break;
        }
        page.items.push(item);
    }
    ok(&page)
}

fn last_id(items: &[SnapshotItem]) -> Option<[u8; 16]> {
    match items.last()? {
        SnapshotItem::Expression(e) => Some(*e.expression_id.as_bytes()),
        SnapshotItem::Channel(_) | SnapshotItem::Role(_) | SnapshotItem::Community(_) => None,
    }
}

/// Sends `event(rev)` to every admitted member's stream, `rev` being the catalogue's
/// revision after the change.
///
/// # Errors
/// `INTERNAL`.
pub(crate) fn announce(
    ctx: &mut Ctx<'_>,
    event: impl FnOnce(String) -> Event,
) -> Result<(), ServiceError> {
    let c = ctx.community()?;
    let current = rev(&expressions::list(ctx.tx, c)?);
    ctx.emit_member(&Audience::Admitted { except: None }, &event(current))
}
