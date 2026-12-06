//! Channel id agreement (specification §7.1): when a command body names a `channel_id` and
//! the envelope carries one too, the two must be equal.

use zaun_community_protocol::command::Command;
use zaun_community_protocol::envelope::ErrorBody;

use crate::service::{Ctx, ServiceError};

/// Checks that the body's `channel_id` (see [`Command::channel_id`]) and the envelope's agree
/// when both are present.
///
/// SPEC: §7.1 states the rule for `channel.update`, `channel.delete`,
/// `channel.permissions.update` and `signal.typing`; it is applied to every body that names a
/// channel (`invite.create`, `sync.events` too), since two different channels in one command
/// have no meaning.
///
/// # Errors
/// `BAD_REQUEST{field: "channel_id"}` when they differ.
pub fn channel_agreement(ctx: &Ctx<'_>, command: &Command) -> Result<(), ServiceError> {
    match (command.channel_id(), ctx.envelope.channel_id) {
        (Some(body), Some(envelope)) if body != envelope => {
            Err(ErrorBody::bad_request(Some("channel_id")).into())
        }
        _ => Ok(()),
    }
}
