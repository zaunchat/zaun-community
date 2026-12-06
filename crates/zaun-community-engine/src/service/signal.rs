//! Ephemeral signals (specification §10.5): `signal.typing`, `signal.presence`. They get no
//! response. The pipeline (`pipeline/signals.rs`) runs these checks with a read-only
//! context, throttles, and delivers live events; these handlers only authorise and report
//! what was accepted. Nothing is written.

use serde_json::json;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::Command;
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::json::Patch;

use crate::service::{Ctx, Handled, ok};

/// Routes this group's commands: typing → `{channel_id}` once the member may view and post
/// in the channel; presence → `{viewing?}` with the viewed channel (or `null` for none or a
/// channel the member cannot view), absent when the body does not set it.
///
/// # Errors
/// `FORBIDDEN`, `NOT_FOUND`, `BAD_REQUEST` (no channel), `NOT_BOUND`.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::SignalTyping(b) => {
            let ch = ctx
                .envelope
                .channel_id
                .or(b.channel_id)
                .ok_or_else(|| ErrorBody::bad_request(Some("channel_id")))?;
            let view = ctx.visible_channel(ch)?;
            ctx.require(Some(&view), false, Permissions::empty())?;
            ok(&json!({ "channel_id": ch }))
        }
        Command::SignalPresence(b) => {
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
        _ => crate::service::not_yet(),
    }
}
