//! `signal.typing` (specification §10.5): `{channel_id}` once the member may view and post in
//! the channel.

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::signal::Typing;
use zaun_community_protocol::envelope::ErrorBody;

use crate::service::{Ctx, Handled, ok};

/// Authorises a typing signal and reports its channel.
///
/// # Errors
/// `FORBIDDEN`, `NOT_FOUND`, `BAD_REQUEST` (no channel), `NOT_BOUND`.
pub(crate) fn typing(ctx: &mut Ctx<'_>, b: &Typing) -> Handled {
    let ch = ctx
        .envelope
        .channel_id
        .or(b.channel_id)
        .ok_or_else(|| ErrorBody::bad_request(Some("channel_id")))?;
    let view = ctx.visible_channel(ch)?;
    ctx.require(Some(&view), false, Permissions::empty())?;
    ok(&json!({ "channel_id": ch }))
}
