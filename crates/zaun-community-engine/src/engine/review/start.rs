//! Holding a command after its handler decided to, a resend of one that is held, and asking
//! each review bot in turn.

use std::sync::Arc;

use zaun_community_protocol::envelope::{CommandEnvelope, ErrorBody, Reason};
use zaun_community_protocol::ids::{CommunityId, MemberId, RequestId};
use zaun_community_protocol::limits::{REVIEW_TIMEOUT_DEFAULT_MS, REVIEW_TIMEOUT_MS};

use crate::Engine;
use crate::bot_policy::BotEffect;
use crate::pipeline::{Reply, error_reply};
use crate::service::review::reviewers;
use crate::service::review::state::{Held, Hold};
use crate::transport::{Control, Effects};

impl Engine {
    /// Holds what a handler held (after its transaction committed) and asks its first bot.
    pub(crate) fn start_review(
        &mut self,
        hold: Hold,
        env: CommandEnvelope,
        now: u64,
        out: &mut Effects,
    ) {
        let Some(request_id) = env.request_id else {
            return;
        };
        let held = Held {
            hold,
            env,
            request_id,
            flags: Vec::new(),
            deadline: now,
        };
        let id = self.host.reviews.borrow_mut().insert(held);
        self.ask(id, now, out);
    }

    /// The answer to a resend of a held command (§7.3): nothing yet, so it is neither run
    /// nor reviewed twice; `CONFLICT{request_id_reused}` when the id names another command.
    /// `None` when nothing is held under that id.
    pub(crate) fn held_resend(
        &self,
        c: CommunityId,
        m: MemberId,
        request_id: RequestId,
        env: &CommandEnvelope,
    ) -> Option<Reply> {
        let reviews = self.host.reviews.borrow();
        let held = reviews.find(c, m, request_id)?;
        if held.env.kind == env.kind && held.env.body_hash() == env.body_hash() {
            return Some(Reply::silent());
        }
        Some(error_reply(
            request_id,
            ErrorBody::conflict(Reason::RequestIdReused),
        ))
    }

    /// How long a review bot has, ms.
    fn review_timeout(&self) -> u64 {
        let (lo, hi) = REVIEW_TIMEOUT_MS;
        let set = self.host.bots.as_ref().map(|p| p.review_timeout_ms);
        set.unwrap_or(REVIEW_TIMEOUT_DEFAULT_MS).clamp(lo, hi)
    }

    /// Hands held command `id` to its current bot, or publishes it once no bot is left. A
    /// bot that no longer runs (or no longer reviews) is unavailable.
    pub(crate) fn ask(&mut self, id: u64, now: u64, out: &mut Effects) {
        loop {
            let next = {
                let reviews = self.host.reviews.borrow();
                let Some(h) = reviews.get(id) else {
                    return;
                };
                let first = h.hold.queue.front().copied();
                first.map(|b| (h.hold.community, b, Arc::clone(&h.hold.item)))
            };
            let Some((c, bot, item)) = next else {
                self.publish_reviewed(id, now, out);
                return;
            };
            let policy = self.host.bots.as_ref();
            match reviewers::still_reviews(self.db.conn(), c, bot.bot, policy) {
                Ok(true) => {
                    let deadline = now.saturating_add(self.review_timeout());
                    if let Some(h) = self.host.reviews.borrow_mut().get_mut(id) {
                        h.deadline = deadline;
                    }
                    out.control.push(Control::Bot(BotEffect::Review {
                        bot_id: bot.bot,
                        review_id: id,
                        item: Box::new((*item).clone()),
                    }));
                    return;
                }
                Ok(false) => {}
                Err(e) => self.note(format!("review: {e}")),
            }
            if !self.skip_unavailable(id, now, out) {
                return;
            }
        }
    }
}
