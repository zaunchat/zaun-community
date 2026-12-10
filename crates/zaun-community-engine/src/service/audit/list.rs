//! `audit.list` (specification §8.8). Entries are written by
//! [`crate::service::Ctx::audit`].

use std::collections::HashMap;

use serde_json::Value;
use zaun_community_protocol::b64;
use zaun_community_protocol::command::audit::{List, Page};
use zaun_community_protocol::limits::PAGE_BYTES;

use crate::prelude::*;
use crate::service::common::budget::{fit, json_len};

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
/// `action` and one `actor_id`; entries about channels the actor cannot see are omitted before paging, so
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
    // `target_id` is a `target.c` as entries show it: base64url of the stored id. Text that
    // is not base64url names no entry.
    let target = match body.target_id.as_deref().map(b64::decode) {
        Some(Ok(bytes)) => Some(bytes),
        Some(Err(_)) => {
            return ok(&Page {
                entries: Vec::new(),
                has_more: false,
            });
        }
        None => None,
    };
    let filter = crate::repo::audit::read::Filter {
        action: body.action.as_deref(),
        actor: body.actor_id,
        target: target.as_deref(),
    };
    let wanted = body
        .target_id
        .as_deref()
        .map(|t| Value::String(t.to_owned()));
    let want = body.limit as usize + 1;
    let batch = body.limit + 1;
    let mut seen: HashMap<ChannelId, bool> = HashMap::new();
    let mut entries = Vec::with_capacity(want);
    while entries.len() < want {
        let rows = crate::repo::audit::read::below(ctx.tx, c, below, &filter, batch)?;
        let done = rows.len() < batch as usize;
        for row in rows {
            below = row.seq;
            let visible = match crate::service::audit::view::concerned_channel(&row) {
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
            let entry = crate::service::audit::view::entry(row);
            // A community-wide entry shows no `target.c`, and a non-canonical spelling of
            // the same bytes is not the text asked for.
            let named = wanted
                .as_ref()
                .is_none_or(|w| entry.target.c.as_ref() == Some(w));
            if visible && named && entries.len() < want {
                entries.push(entry);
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
