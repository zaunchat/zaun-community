//! Emergency lockdown and reports (specification §8.10): `moderation.lockdown.*`,
//! `report.*`. Routed by [`route`]. The active lockdown is already read by [`super::Actor::load`]
//! and applied by the resolver (step 7c) and `message.send` (forced slowmode).
//!
//! Entry points for other parts of the engine:
//! - [`lock_query::active_restrictions`]: the command-checked lockdown restrictions;
//! - [`lock_expire::moderation_tick`]: lockdown expiry and report retention, for `tick.rs`.

#[path = "../repo/mod_codec.rs"]
mod mod_codec;
#[path = "../repo/mod_evidence.rs"]
mod mod_evidence;
#[path = "../repo/mod_lockdown_ops.rs"]
mod mod_lockdown_ops;
#[path = "../repo/mod_lockdowns.rs"]
mod mod_lockdowns;
#[path = "../repo/mod_report_ops.rs"]
mod mod_report_ops;
#[path = "../repo/mod_report_text.rs"]
mod mod_report_text;
#[path = "../repo/mod_reports.rs"]
mod mod_reports;

#[path = "lock_cmd.rs"]
mod lock_cmd;
#[path = "lock_emit.rs"]
mod lock_emit;
#[path = "lock_expire.rs"]
pub(crate) mod lock_expire;
#[path = "lock_map.rs"]
mod lock_map;
#[path = "lock_query.rs"]
pub(crate) mod lock_query;
#[cfg(test)]
#[path = "lock_tests.rs"]
mod lock_tests;
#[path = "lock_view.rs"]
mod lock_view;
#[path = "report_create.rs"]
mod report_create;
#[path = "report_flow.rs"]
mod report_flow;
#[path = "report_read.rs"]
mod report_read;
#[path = "report_view.rs"]
mod report_view;
#[path = "report_who.rs"]
mod report_who;

use zaun_community_protocol::command::Command;

use super::{
    Actor, Audience, ChannelView, Ctx, Handled, ServiceError, event_json, message_history, ok,
    resolve_audience,
};

/// Routes this group's commands.
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    use Command as C;
    match command {
        C::LockdownGet(_) => lock_cmd::get(ctx),
        C::LockdownEnable(b) => lock_cmd::enable(ctx, b),
        C::LockdownDisable(_) => lock_cmd::disable(ctx),
        C::ReportCreate(b) => report_create::create(ctx, b),
        C::ReportList(b) => report_read::list(ctx, b),
        C::ReportGet(b) => report_read::get(ctx, b),
        C::ReportReview(b) => report_flow::review(ctx, b),
        C::ReportResolve(b) => report_flow::resolve(ctx, b),
        _ => super::not_yet(),
    }
}
