//! `expression.upload` (§8.16): stages the pieces of an image, keyed by its hash, one image
//! per member. A piece the host already holds (a resend, an overlap) adds nothing, a piece
//! at offset 0 starts the image again, and the last piece must give the declared hash.

use zaun_community_protocol::command::expression::{Upload, Uploaded};
use zaun_community_protocol::crypto::Sha3Hasher;

use crate::prelude::*;
use crate::repo::expressions::uploads::{self, Staged};
use crate::repo::expressions::{bytes_used, has_hash};
use crate::service::expressions::limits;

/// `expression.upload`: `MANAGE_EMOJIS`.
///
/// # Errors
/// `UNSUPPORTED_FEATURE`, `FORBIDDEN`, `TIMED_OUT`, `CONFLICT{limit_reached}` (the image
/// would pass the community's byte quota), `CONFLICT{invalid_state}` (a piece after a gap),
/// `BAD_REQUEST{sha3_256}` (the whole image has another hash), `INTERNAL`.
pub(crate) fn upload(ctx: &mut Ctx<'_>, body: &Upload) -> Handled {
    let limits = limits(ctx)?;
    ctx.require(None, false, Permissions::empty())?;
    let actor = ctx.actor()?.clone();
    let (c, m) = (actor.community, actor.id());
    let known = has_hash(ctx.tx, c, &body.sha3_256)?.is_some();
    if !known && bytes_used(ctx.tx, c)?.saturating_add(body.size) > limits.max_bytes {
        return Err(ErrorBody::conflict(Reason::LimitReached).into());
    }
    let mut staged = match uploads::get(ctx.tx, c, m)? {
        Some(s) if s.sha3_256 == body.sha3_256 && s.size == body.size && body.offset > 0 => s,
        _ => Staged {
            sha3_256: body.sha3_256.clone(),
            size: body.size,
            data: Vec::new(),
        },
    };
    let have = staged.data.len() as u64;
    if body.offset > have {
        return Err(ErrorBody::conflict(Reason::InvalidState).into());
    }
    let end = body.offset.saturating_add(body.data.len() as u64);
    if end > have {
        let skip = usize::try_from(have - body.offset).unwrap_or(usize::MAX);
        staged
            .data
            .extend_from_slice(body.data.get(skip..).unwrap_or_default());
    }
    if staged.data.len() as u64 == staged.size {
        let mut h = Sha3Hasher::new();
        h.update(&staged.data);
        if h.finalize().as_slice() != staged.sha3_256.as_slice() {
            return Err(ErrorBody::bad_request(Some("sha3_256")).into());
        }
    }
    uploads::put(ctx.tx, c, m, &staged, ctx.now_ms)?;
    ok(&Uploaded {
        received: staged.data.len() as u64,
    })
}
