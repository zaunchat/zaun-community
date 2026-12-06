//! A command's charges as they are added up (specification §12 layering): the member or
//! connection scope plus the channel, community and host aggregates, adjusted by the sender's
//! [`Standing`] (F6).

use zaun_community_protocol::envelope::RateCategory as K;
use zaun_community_protocol::ids::{ChannelId, CommunityId};

use crate::pipeline::guard::rl_limiter::{Charge, Who};
use crate::pipeline::guard::rl_standing::{MODERATOR_SPARED, Standing};

/// The charges so far, and who pays them.
pub(super) struct Bill(pub(super) Vec<Charge>, pub(super) Standing);

impl Bill {
    /// An empty bill for a sender of `standing`.
    pub(super) const fn new(standing: Standing) -> Self {
        Self(Vec::new(), standing)
    }

    /// `n` tokens of `category` against `who` (nothing for 0).
    pub(super) fn add(&mut self, who: Who, category: K, n: usize) {
        if n > 0 {
            let n = u32::try_from(n).unwrap_or(u32::MAX);
            self.0.push(Charge { who, category, n });
        }
    }

    /// The community (if known) and host aggregates. A moderator skips the community's for
    /// the [`MODERATOR_SPARED`] categories; a probation member draws from the community's
    /// probation slice instead.
    pub(super) fn aggregate(&mut self, community: Option<CommunityId>, category: K) {
        match community {
            Some(_) if self.spared(category) => {}
            Some(c) if self.1.probation => self.add(Who::Probation(c), category, 1),
            Some(c) => self.add(Who::Community(c), category, 1),
            None => {}
        }
        self.add(Who::Host, category, 1);
    }

    /// Whether the sender is a moderator spared `category`'s community and channel buckets.
    fn spared(&self, category: K) -> bool {
        self.1.moderator && MODERATOR_SPARED.contains(&category)
    }

    /// A message's buckets: the sender, the channel, the community and the host; a
    /// moderator's only the sender's and the host's.
    pub(super) fn messages(
        &mut self,
        me: Who,
        community: Option<CommunityId>,
        channel: Option<ChannelId>,
    ) {
        self.add(me, K::Messages, 1);
        if !self.spared(K::Messages) {
            self.channel((community, channel), K::Messages);
        }
        self.aggregate(community, K::Messages);
    }

    /// `moderation`: the sender, and the host for moderators. Never a community aggregate,
    /// so a raid cannot drain it, and never the host's for a sender the handler will refuse.
    pub(super) fn moderation(&mut self, me: Who) {
        self.add(me, K::Moderation, 1);
        if self.1.moderator {
            self.add(Who::Host, K::Moderation, 1);
        }
    }

    /// The channel's bucket, when both the community and the channel are known.
    pub(super) fn channel(
        &mut self,
        target: (Option<CommunityId>, Option<ChannelId>),
        category: K,
    ) {
        if let (Some(c), Some(ch)) = target {
            self.add(Who::Channel(c, ch), category, 1);
        }
    }
}
