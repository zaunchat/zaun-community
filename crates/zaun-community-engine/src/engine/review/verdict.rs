//! A review bot's verdict, and its absence: a deadline passed, or the bot stopped.

use zaun_community_protocol::command::object::ReviewFailure;
use zaun_community_protocol::ids::BotId;
use zaun_community_protocol::limits::BLOCKED_REASON_MAX;

use crate::Engine;
use crate::review::Verdict;
use crate::service::review::hold::failure;
use crate::service::review::reviewers;
use crate::transport::Effects;

/// A bot's reason, cut to [`BLOCKED_REASON_MAX`] scalars.
fn cut(reason: &str) -> String {
    reason.chars().take(BLOCKED_REASON_MAX).collect()
}

impl Engine {
    /// `bot`'s verdict on held command `id`. One for a command no longer held, or from a
    /// bot it does not wait for now (late, or after a restart), is dropped.
    pub(crate) fn on_review_verdict(
        &mut self,
        id: u64,
        bot: BotId,
        verdict: Verdict,
        now: u64,
        out: &mut Effects,
    ) {
        let current = {
            let reviews = self.host.reviews.borrow();
            reviews.get(id).and_then(|h| h.hold.queue.front().copied())
        };
        let Some(current) = current.filter(|r| r.bot == bot) else {
            return;
        };
        match verdict {
            Verdict::Allow => self.next_bot(id, None, now, out),
            Verdict::Flag(r) => self.next_bot(id, Some((current.member, cut(&r))), now, out),
            Verdict::Block(r) => self.refuse_reviewed(id, Some(current.member), &r, now, out),
            Verdict::Unavailable => {
                if self.skip_unavailable(id, now, out) {
                    self.ask(id, now, out);
                }
            }
        }
    }

    /// The current bot is done with `id` (with its flag, if any): ask the next.
    fn next_bot(
        &mut self,
        id: u64,
        flag: Option<(zaun_community_protocol::ids::MemberId, String)>,
        now: u64,
        out: &mut Effects,
    ) {
        if let Some(h) = self.host.reviews.borrow_mut().get_mut(id) {
            h.hold.queue.pop_front();
            h.flags.extend(flag);
        }
        self.ask(id, now, out);
    }

    /// The current bot cannot answer `id`. Under `open` it is skipped (`true`: ask the
    /// next); under `closed` the command is refused with `BLOCKED{"review unavailable"}`.
    pub(crate) fn skip_unavailable(&mut self, id: u64, now: u64, out: &mut Effects) -> bool {
        let Some(c) = self.host.reviews.borrow().get(id).map(|h| h.hold.community) else {
            return false;
        };
        let policy = failure(self.db.conn(), c).unwrap_or(ReviewFailure::Open);
        if policy == ReviewFailure::Closed {
            self.refuse_reviewed(id, None, ReviewFailure::UNAVAILABLE, now, out);
            return false;
        }
        if let Some(h) = self.host.reviews.borrow_mut().get_mut(id) {
            h.hold.queue.pop_front();
        }
        true
    }

    /// Held commands whose bot's time is up at `now` get [`Verdict::Unavailable`]; with
    /// `stopped`, so do those whose bot no longer runs (disabled, removed, crashed).
    pub(crate) fn review_timers(&mut self, now: u64, stopped: bool, out: &mut Effects) {
        if self.host.reviews.borrow().is_empty() {
            return;
        }
        let ids = if stopped {
            self.host.reviews.borrow().ids()
        } else {
            self.host.reviews.borrow().due(now)
        };
        for id in ids {
            let found = self.host.reviews.borrow().get(id).and_then(|h| {
                let b = h.hold.queue.front()?;
                Some((h.hold.community, b.bot, h.deadline <= now))
            });
            let Some((c, bot, late)) = found else {
                continue;
            };
            let policy = self.host.bots.as_ref();
            let gone = stopped
                && !reviewers::still_reviews(self.db.conn(), c, bot, policy).unwrap_or(false);
            if late || gone {
                self.on_review_verdict(id, bot, Verdict::Unavailable, now, out);
            }
        }
    }
}
