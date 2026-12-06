//! `community.rotations` (specification §8.1, §4.6).

use zaun_community_protocol::command::community::{RotationPage, Rotations};

use crate::service::community::chain;
use crate::service::community::checks::operated;
use crate::service::{Ctx, Handled, ok};

/// `community.rotations`: a page of the rotation chain from the genesis key (§4.6). Public
/// signed data, so it needs no permission and works for an unbound connection too.
///
/// # Errors
/// `BAD_REQUEST{community_id}`, `HOST_NOT_AUTHORIZED`, `INTERNAL`.
pub(crate) fn rotations(ctx: &Ctx<'_>, body: &Rotations) -> Handled {
    let (c, _) = operated(ctx)?;
    let links = chain::stored(ctx.tx, c)?;
    let skip = usize::try_from(body.after.unwrap_or(0))
        .unwrap_or(usize::MAX)
        .min(links.len());
    let limit = usize::try_from(body.limit).unwrap_or(usize::MAX);
    let page: Vec<_> = links
        .iter()
        .skip(skip)
        .take(limit)
        .map(chain::wire)
        .collect();
    let end = skip + page.len();
    let next = (end < links.len()).then(|| u64::try_from(end).unwrap_or(u64::MAX));
    ok(&RotationPage {
        rotations: page,
        next,
    })
}
