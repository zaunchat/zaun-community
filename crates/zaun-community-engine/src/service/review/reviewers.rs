//! Which bots review a channel's posts and edits (§8.13 "Review"): hosted bots granted
//! `review` (within the operator's current ceiling) that can view the channel, in install
//! order, whether they run now or not.

use rusqlite::Connection;
use zaun_community_protocol::command::object::BotKind;

use crate::bot_policy::{BotPolicy, effective};
use crate::prelude::*;
use crate::repo::bots::{self, BotRow};
use crate::service::review::state::Reviewer;

/// Whether `row` holds an effective `review` grant.
fn reviews(row: &BotRow, policy: Option<&BotPolicy>) -> bool {
    row.kind == BotKind::Hosted && effective(policy, &row.grants).capabilities.review
}

/// The review bots of `view`'s channel, each with whether it runs now. A hosted bot runs only
/// on a host with bots on, while `enabled` or `pending_approval`.
///
/// # Errors
/// SQLite errors.
pub(crate) fn of_channel(
    tx: &Connection,
    c: CommunityId,
    view: &ChannelView,
    policy: Option<&BotPolicy>,
    now: u64,
) -> rusqlite::Result<Vec<(Reviewer, bool)>> {
    let mut out = Vec::new();
    for row in bots::list(tx, c)? {
        if !reviews(&row, policy) {
            continue;
        }
        let sees =
            Actor::load(tx, c, row.member_id, now)?.is_some_and(|a| view.visible_to(&a, now));
        if sees {
            let runs = policy.is_some() && bots::runs(&row);
            let r = Reviewer {
                bot: row.bot_id,
                member: row.member_id,
            };
            out.push((r, runs));
        }
    }
    Ok(out)
}

/// Whether `bot` of `c` still runs and reviews: the engine asks it, or skips it.
///
/// # Errors
/// SQLite errors.
pub(crate) fn still_reviews(
    tx: &Connection,
    c: CommunityId,
    bot: zaun_community_protocol::ids::BotId,
    policy: Option<&BotPolicy>,
) -> rusqlite::Result<bool> {
    Ok(policy.is_some()
        && bots::find(tx, bot)?
            .is_some_and(|(bc, row)| bc == c && bots::runs(&row) && reviews(&row, policy)))
}
