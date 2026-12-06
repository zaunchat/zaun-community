//! Emergency lockdown and reports (specification §8.10): `moderation.lockdown.*`,
//! `report.*`. Routed by [`route`]. The active lockdown is already read by [`crate::service::Actor::load`]
//! and applied by the resolver (step 7c) and `message.send` (forced slowmode).
//!
//! Entry points for other parts of the engine:
//! - [`lock_query::active_restrictions`]: the command-checked lockdown restrictions;
//! - [`lock_expire::moderation_tick`]: lockdown expiry and report retention, for `tick.rs`.

pub(crate) mod emit;
pub(crate) mod expire;
pub(crate) mod get;
pub(crate) mod query;
pub(crate) mod restrictions;
#[cfg(test)]
mod tests;
pub(crate) mod view;

use zaun_community_protocol::command::Command;

use crate::service::{Ctx, Handled};

/// Routes this group's commands.
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    use Command as C;
    match command {
        C::LockdownGet(_) => get::get(ctx),
        C::LockdownEnable(b) => get::enable(ctx, b),
        C::LockdownDisable(_) => get::disable(ctx),
        C::ReportCreate(b) => crate::service::reports::create::create(ctx, b),
        C::ReportList(b) => crate::service::reports::list::list(ctx, b),
        C::ReportGet(b) => crate::service::reports::list::get(ctx, b),
        C::ReportReview(b) => crate::service::reports::review::review(ctx, b),
        C::ReportResolve(b) => crate::service::reports::review::resolve(ctx, b),
        _ => crate::service::not_yet(),
    }
}
