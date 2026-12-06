//! `community.icon.get` (specification §8.1).

use zaun_community_protocol::command::community::Icon;
use zaun_community_protocol::envelope::ErrorBody;

use crate::repo::communities;
use crate::service::community::chain;
use crate::service::community::checks::operated;
use crate::service::{Ctx, Handled, ok};

/// `community.icon.get`: the stored icon whose hash the current descriptor names.
///
/// # Errors
/// `NOT_FOUND` (the descriptor has no icon), `HOST_NOT_AUTHORIZED`, `INTERNAL`.
pub(crate) fn icon_get(ctx: &Ctx<'_>) -> Handled {
    let (c, rec) = operated(ctx)?;
    let wanted = chain::decode(&rec.descriptor)?
        .icon
        .ok_or_else(ErrorBody::not_found)?;
    match communities::admin::icon(ctx.tx, c)? {
        Some((hash, icon)) if hash == wanted => ok(&Icon { icon }),
        _ => Err(ErrorBody::not_found().into()),
    }
}
