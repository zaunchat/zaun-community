//! `signal.presence` (specification §10.5): `{viewing?}` with the viewed channel (or `null`
//! for none or a channel the member cannot view), absent when the body does not set it.

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::signal::Presence;
use zaun_community_protocol::json::Patch;

use crate::service::{Ctx, Handled, ok};

/// Authorises a presence signal and reports what it views.
///
/// # Errors
/// `FORBIDDEN`, `NOT_BOUND`.
pub(crate) fn presence(ctx: &mut Ctx<'_>, b: &Presence) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    match &b.viewing {
        Patch::Keep => ok(&json!({})),
        Patch::Clear => ok(&json!({ "viewing": null })),
        Patch::Set(ch) => {
            let seen = ctx.visible_channel(*ch).is_ok().then_some(*ch);
            ok(&json!({ "viewing": seen }))
        }
    }
}
