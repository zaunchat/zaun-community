//! Reports (specification §8.10, permissions §4.6): `report.create`, `.list`, `.get`,
//! `.review`, `.resolve`.

pub(crate) mod create;
pub(crate) mod get;
pub(crate) mod list;
pub(crate) mod reporter;
pub(crate) mod resolve;
pub(crate) mod review;
pub(crate) mod view;

use zaun_community_protocol::command::Command;

use crate::service::{Ctx, Handled, not_yet};

/// Routes this group's commands.
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::ReportCreate(b) => create::create(ctx, b),
        Command::ReportList(b) => list::list(ctx, b),
        Command::ReportGet(b) => get::get(ctx, b),
        Command::ReportReview(b) => review::review(ctx, b),
        Command::ReportResolve(b) => resolve::resolve(ctx, b),
        _ => not_yet(),
    }
}
