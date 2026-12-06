//! Reactions (specification §8.5, permissions §4.5): `reaction.add`, `reaction.remove`.
//!
//! This file also mounts the §7.1 channel agreement check that `dispatch` runs first.

pub(crate) mod add;
pub(crate) mod remove;
pub(crate) mod target;

use zaun_community_protocol::command::Command;

use crate::service::reactions::add::add;
use crate::service::reactions::remove::remove;
use crate::service::{Ctx, Handled};

/// Routes this group's commands.
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::ReactionAdd(b) => add(ctx, b),
        Command::ReactionRemove(b) => remove(ctx, b),
        _ => crate::service::not_yet(),
    }
}
