//! `on-review` (§8.13 "Review"): the item from its JSON, and the verdict the host reports.

use crate::bindings::zaun::bot::types::{ReviewItem, Verdict};
use crate::convert::inbound::review;
use crate::report::ReviewVerdict;

/// The WIT item of a held post's JSON; `None` when it does not parse.
pub(super) fn item(json: &str) -> Option<ReviewItem> {
    serde_json::from_str(json).ok().map(|v| review::item(&v))
}

/// What the host is told: the bot's verdict, or [`ReviewVerdict::Unavailable`] without one.
pub(super) fn verdict(v: Option<Verdict>) -> ReviewVerdict {
    match v {
        Some(Verdict::Allow) => ReviewVerdict::Allow,
        Some(Verdict::Block(r)) => ReviewVerdict::Block(r),
        Some(Verdict::Flag(r)) => ReviewVerdict::Flag(r),
        None => ReviewVerdict::Unavailable,
    }
}
