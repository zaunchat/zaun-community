//! The posts and edits held for review (§8.13 "Review"), in memory only. A verdict never
//! outlives the process (the runtime that would give it restarts too), so a restart drops them
//! all: nothing was stored or announced for them, and the sender's resend of the same
//! `request_id` runs afresh. An item leaves when it is published or refused; the per-member,
//! per-community and host caps ([`HOST_MAX`]) bound how many wait.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use zaun_community_protocol::envelope::CommandEnvelope;
use zaun_community_protocol::ids::{BotId, MessageId, RequestId};

use crate::prelude::*;
use crate::review::ReviewItem;

/// Items held at once on the whole host; beyond it the community's `review_failure` applies.
pub(crate) const HOST_MAX: usize = 10_000;

/// A review bot of a community, by its installation and its member.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reviewer {
    /// The installation.
    pub bot: BotId,
    /// Its member (the reporter of its flags, the actor of its blocks).
    pub member: MemberId,
}

/// What a handler asks to hold, decided inside its transaction; the engine holds it after
/// commit.
#[derive(Debug, Clone)]
pub(crate) struct Hold {
    /// The author's community.
    pub community: CommunityId,
    /// The author.
    pub member: MemberId,
    /// The message id the post will take, or the edited message's.
    pub message_id: MessageId,
    /// What the bots get.
    pub item: Arc<ReviewItem>,
    /// The review bots, in install order.
    pub queue: VecDeque<Reviewer>,
}

/// One held command.
#[derive(Debug)]
pub(crate) struct Held {
    /// The decided hold.
    pub hold: Hold,
    /// The command, run again once every bot allowed it.
    pub env: CommandEnvelope,
    /// Its `request_id`.
    pub request_id: RequestId,
    /// Flags so far: the flagging bot's member and its reason.
    pub flags: Vec<(MemberId, String)>,
    /// When the bot asked now must have answered, ms.
    pub deadline: u64,
}

/// Every held command, by review id (never reused while the process runs).
#[derive(Debug, Default)]
pub struct HeldReviews {
    next_id: u64,
    held: BTreeMap<u64, Held>,
}

impl HeldReviews {
    /// Holds `held`; returns its review id.
    pub(crate) fn insert(&mut self, held: Held) -> u64 {
        self.next_id = self.next_id.wrapping_add(1);
        self.held.insert(self.next_id, held);
        self.next_id
    }

    /// The held command `id`.
    pub(crate) fn get(&self, id: u64) -> Option<&Held> {
        self.held.get(&id)
    }

    /// The held command `id`, to change.
    pub(crate) fn get_mut(&mut self, id: u64) -> Option<&mut Held> {
        self.held.get_mut(&id)
    }

    /// Takes the held command `id` out.
    pub(crate) fn remove(&mut self, id: u64) -> Option<Held> {
        self.held.remove(&id)
    }

    /// The held command of member `m` of `c` with `request_id`, if any.
    pub(crate) fn find(&self, c: CommunityId, m: MemberId, request_id: RequestId) -> Option<&Held> {
        self.held
            .values()
            .find(|h| h.hold.community == c && h.hold.member == m && h.request_id == request_id)
    }

    /// How many are held for member `m` of `c`, for `c`, and on the host.
    pub(crate) fn counts(&self, c: CommunityId, m: MemberId) -> (usize, usize, usize) {
        let ours = self.held.values().filter(|h| h.hold.community == c);
        let (mut member, mut community) = (0, 0);
        for h in ours {
            community += 1;
            member += usize::from(h.hold.member == m);
        }
        (member, community, self.held.len())
    }

    /// The ids of every held command, oldest first.
    pub(crate) fn ids(&self) -> Vec<u64> {
        self.held.keys().copied().collect()
    }

    /// The ids whose bot's time is up at `now`.
    pub(crate) fn due(&self, now: u64) -> Vec<u64> {
        let late = self.held.iter().filter(|(_, h)| h.deadline <= now);
        late.map(|(id, _)| *id).collect()
    }

    /// The earliest deadline.
    pub(crate) fn next_due(&self) -> Option<u64> {
        self.held.values().map(|h| h.deadline).min()
    }

    /// Whether nothing is held.
    pub(crate) fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// Drops every item of a community that is gone (purged).
    pub(crate) fn forget_community(&mut self, c: CommunityId) {
        self.held.retain(|_, h| h.hold.community != c);
    }
}
