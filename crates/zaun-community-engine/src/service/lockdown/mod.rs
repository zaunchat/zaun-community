//! Emergency lockdown (specification §8.10): `moderation.lockdown.get`, `.enable`,
//! `.disable`. Routed by [`route`]. The active lockdown is already read by [`crate::service::Actor::load`]
//! and applied by the resolver (step 7c) and `message.send` (forced slowmode).
//!
//! Entry points for other parts of the engine:
//! - [`query::active_restrictions`]: the command-checked lockdown restrictions;
//! - [`expire::moderation_tick`]: lockdown expiry and report retention, for `tick.rs`.

pub(crate) mod disable;
pub(crate) mod emit;
pub(crate) mod enable;
pub(crate) mod expire;
pub(crate) mod get;
pub(crate) mod query;
pub(crate) mod restrictions;
#[cfg(test)]
mod tests;
pub(crate) mod view;

use zaun_community_protocol::command::Command;

use crate::service::{Ctx, Handled, not_yet};

/// Routes this group's commands.
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::LockdownGet(_) => get::get(ctx),
        Command::LockdownEnable(b) => enable::enable(ctx, b),
        Command::LockdownDisable(_) => disable::disable(ctx),
        _ => not_yet(),
    }
}
