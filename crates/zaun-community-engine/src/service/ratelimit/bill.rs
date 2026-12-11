//! A command's charges as they are added up (specification §12 layering): the member or
//! connection scope plus the channel, community and host aggregates, adjusted by the sender's
//! [`Standing`] (F6): its share of its own content budgets (`trust.rs`), whether a cooldown
//! refuses it (`offenders.rs`), and a message's weight at the host (its fan-out).

use zaun_community_protocol::envelope::RateCategory as K;

use crate::prelude::*;
use crate::service::ratelimit::limiter::{Charge, Who};
use crate::service::ratelimit::standing::{MODERATOR_SPARED, Standing};
use crate::service::ratelimit::trust::CONTENT;

/// The categories a cooldown refuses: what a member posts or changes, and admission
/// attempts. Never reads, voice, `commands` (acks), `hello` (a cooling member must still
/// reconnect) or `moderation`.
const COOLED: [K; 12] = [
    K::Messages,
    K::Reactions,
    K::Mentions,
    K::Attachments,
    K::Profile,
    K::Interactions,
    K::Dms,
    K::Search,
    K::Reports,
    K::InviteRedeem,
    K::MembershipRequest,
    K::CommunityCreate,
];

/// The charges so far, and who pays them.
pub(crate) struct Bill(pub(crate) Vec<Charge>, pub(crate) Standing);

impl Bill {
    /// An empty bill for a sender of `standing`.
    pub(crate) const fn new(standing: Standing) -> Self {
        Self(Vec::new(), standing)
    }

    /// `n` tokens of `category` against `who` (nothing for 0).
    pub(crate) fn add(&mut self, who: Who, category: K, n: usize) {
        if n == 0 {
            return;
        }
        let own = who.is_own();
        // The owner's moderation budget scales too: nothing locks the owner out of it.
        let owners = self.1.owner && category == K::Moderation;
        // The attachment count is not scaled, only the bytes.
        let content = CONTENT.contains(&category)
            && (category != K::Attachments || matches!(who, Who::MemberBytes(..)));
        let pct = match who {
            Who::Bot(..) | Who::BotEdits(..) => self.1.bot.unwrap_or(100),
            _ if own && (content || owners) => self.1.pct,
            _ => 100,
        };
        let cool = own && !self.1.owner && COOLED.contains(&category);
        let n = u32::try_from(n).unwrap_or(u32::MAX);
        self.0.push(Charge {
            who,
            category,
            n,
            pct,
            cool,
        });
        // A bot's host-wide tokens also come out of the bots' share.
        if who == Who::Host && self.1.bot.is_some() {
            self.0.push(Charge {
                who: Who::Bots,
                category,
                n,
                pct: 100,
                cool: false,
            });
        }
    }

    /// `n` tokens of a bot's own budget of `category` (its edits apart); nothing for anyone
    /// else.
    pub(crate) fn bot(&mut self, me: Who, edit: bool, category: K, n: usize) {
        if let (Some(_), Who::Member(c, m)) = (self.1.bot, me) {
            let who = if edit {
                Who::BotEdits(c, m)
            } else {
                Who::Bot(c, m)
            };
            self.add(who, category, n);
        }
    }

    /// The community (if known) and host aggregates. A moderator skips the community's for
    /// the [`MODERATOR_SPARED`] categories; a probation member draws from the community's
    /// probation slice instead.
    pub(crate) fn aggregate(&mut self, community: Option<CommunityId>, category: K) {
        self.aggregate_n(community, category, 1);
    }

    /// As [`Bill::aggregate`], with `host` tokens at the host.
    fn aggregate_n(&mut self, community: Option<CommunityId>, category: K, host: usize) {
        match community {
            Some(_) if self.spared(category) => {}
            Some(c) if self.1.probation => self.add(Who::Probation(c), category, 1),
            Some(c) => self.add(Who::Community(c), category, 1),
            None => {}
        }
        self.add(Who::Host, category, host);
    }

    /// Whether the sender is a moderator spared `category`'s community and channel buckets.
    fn spared(&self, category: K) -> bool {
        self.1.moderator && MODERATOR_SPARED.contains(&category)
    }

    /// A message's buckets: `weight` tokens of the sender's, one of the channel's and the
    /// community's, and the host's by fan-out ([`Standing::host_weight`]); a moderator's only
    /// the sender's and the host's.
    pub(crate) fn messages(
        &mut self,
        me: Who,
        community: Option<CommunityId>,
        channel: Option<ChannelId>,
        weight: usize,
    ) {
        self.add(me, K::Messages, weight);
        if !self.spared(K::Messages) {
            self.channel((community, channel), K::Messages);
        }
        let host = usize::try_from(self.1.host_weight()).unwrap_or(1);
        self.aggregate_n(community, K::Messages, host);
    }

    /// `moderation`: the sender, and the host for moderators. Never a community aggregate,
    /// so a raid cannot drain it, and never the host's for a sender the handler will refuse.
    pub(crate) fn moderation(&mut self, me: Who) {
        self.add(me, K::Moderation, 1);
        if self.1.moderator {
            self.add(Who::Host, K::Moderation, 1);
        }
    }

    /// The channel's bucket, when both the community and the channel are known.
    pub(crate) fn channel(
        &mut self,
        target: (Option<CommunityId>, Option<ChannelId>),
        category: K,
    ) {
        if let (Some(c), Some(ch)) = target {
            self.add(Who::Channel(c, ch), category, 1);
        }
    }
}
