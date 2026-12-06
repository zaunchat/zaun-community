//! Ephemeral signals (specification §10.5): `signal.typing`, `signal.presence`. They get no
//! response. The pipeline (`pipeline/signals.rs`) runs these checks with a read-only
//! context, throttles, and delivers live events; these handlers only authorise and report
//! what was accepted. Nothing is written. [`state`] is their in-memory state.

pub(crate) mod presence;
pub(crate) mod state;
pub(crate) mod typing;

use zaun_community_protocol::command::Command;

use crate::service::{Ctx, Handled, not_yet};

/// Routes this group's commands.
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::SignalTyping(b) => typing::typing(ctx, b),
        Command::SignalPresence(b) => presence::presence(ctx, b),
        _ => not_yet(),
    }
}
