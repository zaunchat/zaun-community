//! Posts held for review (specification §8.13 "Review"): items go to the bots' runtime and
//! verdicts back to the engine. Every item handed out gets one verdict: the bot's, or
//! `Unavailable` at once when the runtime cannot take it or the bot stops, so the engine
//! never waits out its timeout for a bot it knows is gone. `pending` holds the items handed to
//! a bot and not answered yet; each leaves with its verdict or its bot's stop. A verdict
//! report the runtime dropped (its report queue full) would leave one behind, so past
//! [`PENDING_MAX`] (the engine's own host-wide cap) the map is cleared: the engine's timeout
//! still covers those items.

use std::collections::HashMap;
use std::time::Duration;

use zaun_bot_runtime::{BotInput, ReviewVerdict};
use zaun_community_engine::review::{ReviewItem, Verdict};
use zaun_community_engine::transport::Inbound;
use zaun_community_protocol::ids::BotId;

use super::Bridge;

/// The most items the bridge tracks.
const PENDING_MAX: usize = 10_000;

/// Items handed to bots and not answered yet, by review id.
pub(in crate::bots) type Pending = HashMap<u64, BotId>;

impl Bridge {
    /// Hands `item` to `bot`, or answers `Unavailable` when it cannot take it.
    pub(super) fn review(&mut self, bot: BotId, review_id: u64, item: &ReviewItem) {
        let Ok(json) = serde_json::to_string(item) else {
            self.verdict(bot, review_id, Verdict::Unavailable);
            return;
        };
        let input = BotInput::Review {
            review_id,
            item: json,
            within: Duration::from_millis(self.setup.review_timeout_ms),
        };
        match self.runtime.deliver(&bot.to_b64(), input) {
            Ok(()) => {
                if self.reviews.len() >= PENDING_MAX {
                    self.reviews.clear();
                }
                self.reviews.insert(review_id, bot);
            }
            Err(e) => {
                self.log.debug(format_args!(
                    "bot {}: review not delivered: {e}",
                    bot.to_b64()
                ));
                self.verdict(bot, review_id, Verdict::Unavailable);
            }
        }
    }

    /// The runtime's verdict on `review_id`, passed to the engine.
    pub(super) fn reviewed(&mut self, bot_id: &str, review_id: u64, verdict: ReviewVerdict) {
        let Ok(bot) = BotId::from_b64(bot_id) else {
            return;
        };
        if self.reviews.remove(&review_id).is_none() {
            return;
        }
        let verdict = match verdict {
            ReviewVerdict::Allow => Verdict::Allow,
            ReviewVerdict::Block(r) => Verdict::Block(r),
            ReviewVerdict::Flag(r) => Verdict::Flag(r),
            ReviewVerdict::Unavailable => Verdict::Unavailable,
        };
        self.verdict(bot, review_id, verdict);
    }

    /// `bot` stopped: what it was handed is unavailable now.
    pub(super) fn reviews_of_stopped(&mut self, bot: BotId) {
        let gone: Vec<u64> = self
            .reviews
            .iter()
            .filter(|(_, b)| **b == bot)
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            self.reviews.remove(&id);
            self.verdict(bot, id, Verdict::Unavailable);
        }
    }

    fn verdict(&self, bot: BotId, review_id: u64, verdict: Verdict) {
        let input = Inbound::ReviewVerdict {
            review_id,
            bot_id: bot,
            verdict,
        };
        drop(self.setup.link.inbound().send(input));
    }
}
