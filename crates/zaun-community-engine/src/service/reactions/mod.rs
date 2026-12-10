//! Reactions (specification §8.5, permissions §4.5): `reaction.add`, `reaction.remove`,
//! `reaction.list`, `reaction.clear`.
//!
//! This file also mounts the §7.1 channel agreement check that `dispatch` runs first.

pub(crate) mod add;
pub(crate) mod list;
pub(crate) mod remove;
pub(crate) mod target;

use zaun_community_protocol::command::Command;

use crate::prelude::*;
use crate::service::reactions::add::add;
use crate::service::reactions::remove::remove;

/// Routes this group's commands.
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::ReactionAdd(b) => add(ctx, b),
        Command::ReactionRemove(b) => remove(ctx, b),
        Command::ReactionList(b) => list::list(ctx, b),
        Command::ReactionClear(b) => list::clear(ctx, b),
        _ => not_yet(),
    }
}
