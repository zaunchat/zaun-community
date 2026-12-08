//! `expression.fetch` (§8.16): images by hash, inline, at most `FETCH_BYTES` of them per
//! answer: whole images in the order asked, then a first piece of the next; an image over
//! `INLINE_MAX` is sent as a SimpleX file instead. Only images of this community's live
//! expressions and its members' avatars (§8.3) are served, so a hash says nothing about
//! others.

use zaun_community_protocol::command::expression::{Fetch, Fetched, FetchedPart};
use zaun_community_protocol::expression::{FETCH_BYTES, INLINE_MAX};

use crate::prelude::*;
use crate::repo::expressions::image;

/// `expression.fetch`: any member. Hashes past the budget are in neither list; the client
/// asks again.
///
/// # Errors
/// `BAD_REQUEST{offset}` (past the image's end), `INTERNAL`.
pub(crate) fn fetch(ctx: &mut Ctx<'_>, body: &Fetch) -> Handled {
    ctx.require(None, false, Permissions::empty())?;
    let c = ctx.community()?;
    let store = &ctx.host.expression_store.0;
    let mut out = Fetched {
        parts: Vec::new(),
        missing: Vec::new(),
        files: Vec::new(),
    };
    let mut left = FETCH_BYTES;
    for h in &body.hashes {
        let hash: [u8; 32] = h.as_slice().try_into().unwrap_or([0; 32]);
        let Some((size, _)) = image(ctx.tx, c, &hash)? else {
            out.missing.push(h.clone());
            continue;
        };
        // A big sticker goes as a file from the host's one upload (§8.16).
        if size > INLINE_MAX {
            out.files.push(h.clone());
            ctx.changes.send_images.push(hash);
            continue;
        }
        if left == 0 {
            continue;
        }
        let offset = body.offset.unwrap_or(0);
        if offset >= size {
            return Err(ErrorBody::bad_request(Some("offset")).into());
        }
        // A file the store lost is reported missing: the client shows the fallback.
        let Ok(Some(data)) = store.read(c, &hash, offset, left) else {
            out.missing.push(h.clone());
            continue;
        };
        left = left.saturating_sub(data.len());
        out.parts.push(FetchedPart {
            sha3_256: h.clone(),
            size,
            offset,
            data,
        });
    }
    ok(&out)
}
