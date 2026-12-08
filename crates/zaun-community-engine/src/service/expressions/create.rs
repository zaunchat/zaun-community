//! `expression.create` (§8.16): a custom emoji or sticker from the member's staged image, or
//! from an image another expression of the community already has under the same hash.

use serde_json::json;
use zaun_community_protocol::command::expression::Create;
use zaun_community_protocol::command::object::{Expression, ExpressionKind};
use zaun_community_protocol::event::ExpressionChanged;
use zaun_community_protocol::expression::{Refusal, STICKER_BYTES_MAX, check_image};
use zaun_community_protocol::ids::ExpressionId;

use crate::prelude::*;
use crate::repo::expressions::uploads::Staging;
use crate::repo::expressions::{self, uploads};
use crate::service::expressions::catalogue::announce;
use crate::service::expressions::{limits, store_error};

/// The image `body` names: the community's own copy, or the member's whole staged upload.
fn image(ctx: &Ctx<'_>, body: &Create) -> Result<(Vec<u8>, bool), ServiceError> {
    let actor = ctx.actor()?;
    let (c, m) = (actor.community, actor.id());
    let hash: [u8; 32] = body.sha3_256.as_slice().try_into().unwrap_or([0; 32]);
    if expressions::has_hash(ctx.tx, c, &hash)?.is_some() {
        let max = usize::try_from(STICKER_BYTES_MAX).unwrap_or(usize::MAX);
        let store = &ctx.host.expression_store.0;
        if let Some(bytes) = store.read(c, &hash, 0, max).map_err(|e| store_error(&e))? {
            return Ok((bytes, false));
        }
    }
    match uploads::get(ctx.tx, Staging::Expression, c, m)? {
        Some(s) if s.sha3_256 == body.sha3_256 && s.data.len() as u64 == s.size => {
            Ok((s.data, true))
        }
        Some(_) | None => Err(ErrorBody::conflict(Reason::InvalidState).into()),
    }
}

/// The error for an image the kind does not take.
fn refused(r: Refusal) -> ServiceError {
    match r {
        Refusal::TooLarge(limit) => ErrorBody::payload_too_large(limit).into(),
        Refusal::Image(zaun_community_protocol::expression::ImageError::Mismatch) => {
            ErrorBody::bad_request(Some("mime")).into()
        }
        Refusal::Image(_) | Refusal::TooWide(_) => ErrorBody::bad_request(Some("image")).into(),
    }
}

/// `expression.create`: `MANAGE_EMOJIS`; the kind's count and the community's byte quota;
/// a name no other expression of the kind has; an image that passes the header checks.
/// Every admitted member hears `expression.created`. Audited.
///
/// # Errors
/// `UNSUPPORTED_FEATURE`, `FORBIDDEN`, `TIMED_OUT`, `CONFLICT{limit_reached | name_taken |
/// invalid_state}` (no whole image with that hash), `BAD_REQUEST{image | mime}`,
/// `PAYLOAD_TOO_LARGE`, `INTERNAL`.
pub(crate) fn create(ctx: &mut Ctx<'_>, body: &Create) -> Handled {
    let limits = limits(ctx)?;
    ctx.require(None, false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    let c = actor.community;
    let max = match body.kind {
        ExpressionKind::Emoji => limits.max_emojis,
        ExpressionKind::Sticker => limits.max_stickers,
    };
    if expressions::count(ctx.tx, c, body.kind)? >= max {
        return Err(ErrorBody::conflict(Reason::LimitReached).into());
    }
    if expressions::name_taken(ctx.tx, c, body.kind, &body.name, None)? {
        return Err(ErrorBody::conflict(Reason::NameTaken).into());
    }
    let (bytes, staged) = image(ctx, body)?;
    let info = check_image(body.kind, &bytes, &body.mime).map_err(refused)?;
    let size = bytes.len() as u64;
    if staged && expressions::bytes_used(ctx.tx, c)?.saturating_add(size) > limits.max_bytes {
        return Err(ErrorBody::conflict(Reason::LimitReached).into());
    }
    let hash: [u8; 32] = body.sha3_256.as_slice().try_into().unwrap_or([0; 32]);
    if staged {
        // Written before the commit: a crash between leaves a file the sweep removes.
        let store = &ctx.host.expression_store.0;
        store.put(c, &hash, &bytes).map_err(|e| store_error(&e))?;
        uploads::delete(ctx.tx, Staging::Expression, c, actor.id())?;
    }
    let e = Expression {
        expression_id: ctx.new_id(ExpressionId::random)?,
        kind: body.kind,
        name: body.name.clone(),
        animated: info.animated,
        mime: info.format.mime().to_owned(),
        sha3_256: body.sha3_256.clone(),
        size,
        width: info.width,
        height: info.height,
        description: body.description.clone(),
        tag: body.tag.clone(),
        created_at: ctx.now_ms,
    };
    expressions::insert(ctx.tx, c, &e)?;
    let expression = e.clone();
    announce(ctx, |rev| {
        Event::ExpressionCreated(Box::new(ExpressionChanged { expression, rev }))
    })?;
    ctx.audit(
        "expression.create",
        ("expression", Some(e.expression_id.as_bytes().to_vec())),
        None,
        None,
        &json!({ "name": [null, e.name], "kind": [null, e.kind] }),
    )?;
    ok(&e)
}
