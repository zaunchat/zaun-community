//! Ephemeral signal state (specification §10.5), in memory only and never stored: the
//! per-member throttle, the channel each member views, and each channel's typers waiting for
//! the next coalesced `signal.typing`.

use std::collections::HashMap;

use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};

/// At most one signal per member per channel, and one coalesced typing event per channel,
/// per this many ms (§10.5, §12).
pub const SIGNAL_MS: u64 = 3_000;

#[derive(Debug, Default)]
struct Typing {
    flushed_at: Option<u64>,
    typers: Vec<MemberId>,
}

/// The signal state of one engine.
#[derive(Debug, Default)]
pub struct Signals {
    last: HashMap<(CommunityId, MemberId, Option<ChannelId>), u64>,
    viewing: HashMap<(CommunityId, MemberId), ChannelId>,
    typing: HashMap<(CommunityId, ChannelId), Typing>,
}

/// A coalesced typing event to deliver: the channel and who typed in it.
pub type Flush = (CommunityId, ChannelId, Vec<MemberId>);

impl Signals {
    /// Accepts one signal of `m` for `ch` (`None`: presence) at most every [`SIGNAL_MS`].
    pub fn allow(&mut self, c: CommunityId, m: MemberId, ch: Option<ChannelId>, now: u64) -> bool {
        let last = self.last.entry((c, m, ch)).or_insert(0);
        if *last != 0 && now < last.saturating_add(SIGNAL_MS) {
            return false;
        }
        *last = now.max(1);
        true
    }

    /// Records the channel `m` views (`None`: none). Never forwarded.
    pub fn set_viewing(&mut self, c: CommunityId, m: MemberId, ch: Option<ChannelId>) {
        match ch {
            Some(ch) => self.viewing.insert((c, m), ch),
            None => self.viewing.remove(&(c, m)),
        };
    }

    /// The channel `m` views.
    #[must_use]
    pub fn viewing(&self, c: CommunityId, m: MemberId) -> Option<ChannelId> {
        self.viewing.get(&(c, m)).copied()
    }

    /// Forgets a member whose connection closed.
    pub fn forget(&mut self, c: CommunityId, m: MemberId) {
        self.viewing.remove(&(c, m));
        self.last.retain(|k, _| (k.0, k.1) != (c, m));
    }

    /// Records that `m` types in `ch`.
    pub fn typed(&mut self, c: CommunityId, ch: ChannelId, m: MemberId) {
        let t = self.typing.entry((c, ch)).or_default();
        if !t.typers.contains(&m) {
            t.typers.push(m);
        }
    }

    /// The channels whose coalesced typing event is due at `now`, with their typers.
    pub fn take_due(&mut self, now: u64) -> Vec<Flush> {
        let mut out = Vec::new();
        for ((c, ch), t) in &mut self.typing {
            let due = t
                .flushed_at
                .is_none_or(|f| now >= f.saturating_add(SIGNAL_MS));
            if due && !t.typers.is_empty() {
                t.flushed_at = Some(now);
                out.push((*c, *ch, std::mem::take(&mut t.typers)));
            }
        }
        out
    }

    /// When the next coalesced typing event is due.
    #[must_use]
    pub fn next_due(&self) -> Option<u64> {
        self.typing
            .values()
            .filter(|t| !t.typers.is_empty())
            .map(|t| t.flushed_at.map_or(0, |f| f.saturating_add(SIGNAL_MS)))
            .min()
    }

    /// Drops throttle entries and idle channels older than [`SIGNAL_MS`].
    pub fn sweep(&mut self, now: u64) {
        let fresh = |at: u64| now < at.saturating_add(SIGNAL_MS);
        self.last.retain(|_, at| fresh(*at));
        self.typing
            .retain(|_, t| !t.typers.is_empty() || t.flushed_at.is_some_and(fresh));
    }
}
