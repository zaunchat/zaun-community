//! The channel permissions of many members in one channel at one instant (a fan-out): members
//! whose resolution inputs are equal share one computation (permissions §3).

use std::collections::HashMap;

use zaun_community_protocol::permissions::{Resolved, ShareKey};

use crate::prelude::*;

/// `channel_permissions(m, ch)` of the members of one community in one channel at one `now`,
/// computed once per [`ShareKey`]: every per-member input the resolution reads, so members
/// with equal keys have equal results. A member whose result depends on its id (a member
/// override that applies to it, or a DM) is resolved on its own.
///
/// Valid only while the channel's overrides, the community's roles, admission policy and
/// lockdown stay as they were read (the distributor keeps one per channel and drain batch,
/// within one read transaction). Eviction: dropped with its batch; it holds at most one entry
/// per distinct key among the members it was asked about.
#[derive(Debug)]
pub struct SharedResolutions {
    view: ChannelView,
    now: u64,
    shared: HashMap<ShareKey, Resolved>,
    resolved: usize,
}

impl SharedResolutions {
    /// No member resolved yet in `view` at `now`.
    #[must_use]
    pub fn new(view: ChannelView, now: u64) -> Self {
        Self {
            view,
            now,
            shared: HashMap::new(),
            resolved: 0,
        }
    }

    /// `actor`'s permissions in the channel: the same as
    /// `actor.resolver(now).channel(&view.input())`.
    pub fn of(&mut self, actor: &Actor) -> Resolved {
        let resolver = actor.resolver(self.now);
        let input = self.view.input();
        match resolver.share_key(&input) {
            None => {
                self.resolved += 1;
                resolver.channel(&input)
            }
            Some(key) => *self.shared.entry(key).or_insert_with(|| {
                self.resolved += 1;
                resolver.channel(&input)
            }),
        }
    }

    /// The channel.
    #[must_use]
    pub const fn view(&self) -> &ChannelView {
        &self.view
    }

    /// How many resolutions were computed: at most the members asked about, fewer when
    /// they shared.
    #[must_use]
    pub const fn computed(&self) -> usize {
        self.resolved
    }
}
