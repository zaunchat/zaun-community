//! Custom emoji and stickers (specification §8.16): `expression.upload`, `.create`,
//! `.update`, `.delete` and `.fetch`, the `expressions` snapshot part, custom emoji
//! reactions and stickers on messages.

pub(crate) mod catalogue;
pub(crate) mod create;
pub(crate) mod delete;
pub(crate) mod fetch;
pub(crate) mod react;
pub(crate) mod stickers;
pub(crate) mod update;
pub(crate) mod upload;

use zaun_community_protocol::command::Command;
use zaun_community_protocol::command::object::Expression;
use zaun_community_protocol::ids::ExpressionId;

use crate::expression_store::ExpressionLimits;
use crate::prelude::*;

/// Routes this group's commands.
///
/// # Errors
/// The handler's error.
pub(crate) fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::ExpressionUpload(b) => upload::upload(ctx, b),
        Command::ExpressionCreate(b) => create::create(ctx, b),
        Command::ExpressionUpdate(b) => update::update(ctx, b),
        Command::ExpressionDelete(b) => delete::delete(ctx, b),
        Command::ExpressionFetch(b) => fetch::fetch(ctx, b),
        _ => not_yet(),
    }
}

/// The host's limits; a host that turned expressions off refuses to make or change them.
pub(crate) fn limits(ctx: &Ctx<'_>) -> Result<ExpressionLimits, ServiceError> {
    ctx.host
        .expressions
        .ok_or_else(|| ErrorBody::unsupported_feature("expressions").into())
}

/// A failure of the host's image store: `INTERNAL`, logged on the host.
pub(crate) fn store_error(e: &std::io::Error) -> ServiceError {
    ServiceError::Internal(format!("expression store: {e}"))
}

/// One of the community's expressions, or `NOT_FOUND`.
pub(crate) fn load(ctx: &Ctx<'_>, id: ExpressionId) -> Result<Expression, ServiceError> {
    let c = ctx.community()?;
    crate::repo::expressions::get(ctx.tx, c, id)?.ok_or_else(|| ErrorBody::not_found().into())
}
