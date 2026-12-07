//! Stickers on messages (§8.16): `message.send`'s `sticker_ids` must each be one of this
//! community's stickers. Sending one needs no permission beyond sending the message.

use zaun_community_protocol::command::object::ExpressionKind;
use zaun_community_protocol::ids::ExpressionId;

use crate::prelude::*;
use crate::repo::expressions;

/// Checks that every id is a sticker of the actor's community.
///
/// # Errors
/// `BAD_REQUEST{sticker_ids}`, `INTERNAL`.
pub(crate) fn check(ctx: &Ctx<'_>, ids: &[ExpressionId]) -> Result<(), ServiceError> {
    let c = ctx.community()?;
    for id in ids {
        let sticker =
            expressions::get(ctx.tx, c, *id)?.filter(|e| e.kind == ExpressionKind::Sticker);
        if sticker.is_none() {
            return Err(ErrorBody::bad_request(Some("sticker_ids")).into());
        }
    }
    Ok(())
}
