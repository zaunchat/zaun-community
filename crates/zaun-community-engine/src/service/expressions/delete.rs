//! `expression.delete` (§8.16): the expression goes; its image goes once no other expression
//! of the community uses it (the trash trigger, then the engine's sweep).

use serde_json::json;
use zaun_community_protocol::command::expression::Delete;
use zaun_community_protocol::event::ExpressionDeleted;

use crate::prelude::*;
use crate::repo::expressions;
use crate::service::expressions::catalogue::announce;
use crate::service::expressions::{limits, load};

/// `expression.delete`: `MANAGE_EMOJIS`. Messages keep its id (a placeholder for a sticker,
/// `:name:` for an emoji). Every admitted member hears `expression.deleted`. Audited.
///
/// # Errors
/// `UNSUPPORTED_FEATURE`, `FORBIDDEN`, `TIMED_OUT`, `NOT_FOUND`, `INTERNAL`.
pub(crate) fn delete(ctx: &mut Ctx<'_>, body: &Delete) -> Handled {
    limits(ctx)?;
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    let e = load(ctx, body.expression_id)?;
    expressions::delete(ctx.tx, c, e.expression_id)?;
    announce(ctx, |rev| {
        Event::ExpressionDeleted(ExpressionDeleted {
            expression_id: e.expression_id,
            kind: e.kind,
            rev,
        })
    })?;
    ctx.audit(
        "expression.delete",
        ("expression", Some(e.expression_id.as_bytes().to_vec())),
        None,
        None,
        &json!({ "name": [e.name, null], "kind": [e.kind, null] }),
    )?;
    ok(&Empty {})
}
