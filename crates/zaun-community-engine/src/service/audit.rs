//! `audit.list` (specification §8.8). Routed by [`route`]. Entries are written by
//! [`crate::service::Ctx::audit`].

#[path = "rx_audit_view.rs"]
mod rx_audit_view;

use std::collections::HashMap;

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::Command;
use zaun_community_protocol::command::audit::{List, Page};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::ids::ChannelId;
use zaun_community_protocol::limits::PAGE_BYTES;

use crate::service::budget::{fit, json_len};
use crate::service::{ChannelView, Ctx, Handled, ServiceError, ok};

/// Routes this group's commands.
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::AuditList(b) => list(ctx, b),
        _ => crate::service::not_yet(),
    }
}

/// Whether the actor may see entries about channel `ch` (permissions §7).
///
/// SPEC: an entry about a channel that no longer exists (`channel.delete`) cannot be checked
/// against its overrides; it is shown only to the owner and `ADMINISTRATOR` holders, who
/// could see every channel.
fn sees(ctx: &Ctx<'_>, ch: ChannelId) -> Result<bool, ServiceError> {
    let actor = ctx.actor()?;
    Ok(match ChannelView::load(ctx.tx, actor.community, ch)? {
        Some(view) => view.visible_to(actor, ctx.now_ms),
        None => actor.is_owner || ctx.cp()?.has(Permissions::ADMINISTRATOR),
    })
}

/// `audit.list`: `VIEW_AUDIT_LOG`; newest first, older than `before`, optionally one
/// `action`; entries about channels the actor cannot see are omitted before paging, so
/// pages are full and `has_more` counts only visible entries. A page is cut sooner when its
/// entries' JSON would pass `PAGE_BYTES` (the first always goes), with `has_more`.
///
/// SPEC: a `before` that names no entry of this community is `NOT_FOUND`.
///
/// # Errors
/// `FORBIDDEN`, `TIMED_OUT`, `NOT_FOUND`, `INTERNAL`.
pub fn list(ctx: &mut Ctx<'_>, body: &List) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    let mut below = match body.before {
        Some(id) => {
            crate::repo::audit::read::seq_of(ctx.tx, c, id)?.ok_or_else(ErrorBody::not_found)?
        }
        None => i64::MAX,
    };
    let want = body.limit as usize + 1;
    let batch = body.limit + 1;
    let mut seen: HashMap<ChannelId, bool> = HashMap::new();
    let mut entries = Vec::with_capacity(want);
    while entries.len() < want {
        let rows =
            crate::repo::audit::read::below(ctx.tx, c, below, body.action.as_deref(), batch)?;
        let done = rows.len() < batch as usize;
        for row in rows {
            below = row.seq;
            let visible = match rx_audit_view::concerned_channel(&row) {
                None => true,
                Some(ch) => match seen.get(&ch) {
                    Some(v) => *v,
                    None => {
                        let v = sees(ctx, ch)?;
                        seen.insert(ch, v);
                        v
                    }
                },
            };
            if visible && entries.len() < want {
                entries.push(rx_audit_view::entry(row));
            }
        }
        if done {
            break;
        }
    }
    let mut has_more = entries.len() > body.limit as usize;
    entries.truncate(body.limit as usize);
    has_more |= fit(&mut entries, PAGE_BYTES, json_len);
    ok(&Page { entries, has_more })
}
