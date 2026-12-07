//! Whether a checked `message.send` or `message.edit` is held for review (§8.13 "Review").
//! Nobody is exempt by role: moderators and the owner are reviewed too, and a bot that wants
//! to skip someone reads the author's permissions in the item. Bots' own messages and DMs
//! are not reviewed.

use std::collections::VecDeque;
use std::sync::Arc;

use zaun_community_protocol::command::object::ReviewFailure;
use zaun_community_protocol::ids::MessageId;
use zaun_community_protocol::limits::REVIEW_HELD_MAX;

use crate::prelude::*;
use crate::repo::{bots, communities};
use crate::review::ReviewItem;
use crate::service::common::views;
use crate::service::review::reviewers;
use crate::service::review::state::{HOST_MAX, Hold};

/// `BLOCKED{reason: "review unavailable"}`.
fn unavailable() -> ServiceError {
    ErrorBody::blocked(ReviewFailure::UNAVAILABLE).into()
}

/// The community's `review_failure`.
///
/// # Errors
/// SQLite errors.
pub(crate) fn failure(
    tx: &rusqlite::Connection,
    c: CommunityId,
) -> rusqlite::Result<ReviewFailure> {
    Ok(communities::get(tx, c)?.map_or(ReviewFailure::Open, |r| views::profile(&r).review_failure))
}

/// What to do with `author`'s post or edit of `message_id` in `view`, once every other check
/// passed: `None` publishes it now (already reviewed, a bot's or a DM's, no review bot here,
/// or under `open` every review bot stopped or the holds full), `Some` holds it.
///
/// # Errors
/// `BLOCKED{reason: "review unavailable"}` under `closed` when a review bot is stopped or the
/// holds are full; SQLite errors.
pub(crate) fn decide(
    ctx: &Ctx<'_>,
    author: &Actor,
    view: &ChannelView,
    message_id: MessageId,
    item: impl FnOnce() -> Result<ReviewItem, ServiceError>,
) -> Result<Option<Box<Hold>>, ServiceError> {
    let c = author.community;
    if ctx.review.is_some() || view.dm.is_some() {
        return Ok(None);
    }
    if bots::of_member(ctx.tx, c, author.id())?.is_some() {
        return Ok(None);
    }
    let policy = ctx.host.bots.as_ref();
    let found = reviewers::of_channel(ctx.tx, c, view, policy, ctx.now_ms)?;
    if found.is_empty() {
        return Ok(None);
    }
    let closed = failure(ctx.tx, c)? == ReviewFailure::Closed;
    if closed && found.iter().any(|(_, runs)| !runs) {
        return Err(unavailable());
    }
    let queue: VecDeque<_> = found
        .into_iter()
        .filter(|(_, r)| *r)
        .map(|(b, _)| b)
        .collect();
    if queue.is_empty() {
        return Ok(None);
    }
    let (member, community, host) = ctx.host.reviews.borrow().counts(c, author.id());
    if member >= REVIEW_HELD_MAX.0 || community >= REVIEW_HELD_MAX.1 || host >= HOST_MAX {
        return if closed { Err(unavailable()) } else { Ok(None) };
    }
    Ok(Some(Box::new(Hold {
        community: c,
        member: author.id(),
        message_id,
        item: Arc::new(item()?),
        queue,
    })))
}
